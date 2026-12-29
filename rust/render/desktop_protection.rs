use super::{Error, Snapshot};
use loom_render::runtime::Display;

fn inherit(flags: &mut [u8], parent: impl Fn(usize) -> Option<u32>) -> Result<(), Error> {
    let mut path = Vec::new();
    for i in 0..flags.len() {
        if flags[i] != 0 { continue; }
        match parent(i) {
            None => { flags[i] = 2; continue; }
            Some(p) if (p as usize) < i => { flags[i] = flags[p as usize]; continue; }
            Some(_) => {}
        }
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

#[derive(Default)]
pub(super) struct Coverage {
    revision: Option<(u64, u64, bool, bool)>,
    guarded: Vec<u8>,
    hidden: Vec<u8>,
}

impl Coverage {
    fn update(&mut self, s: &Snapshot<'_, '_>, empty_secret_host: bool, redacting: bool) -> Result<(), Error> {
        let key = (s.session_id, s.session.revision(), empty_secret_host, redacting);
        if self.revision == Some(key) { return Ok(()); }
        self.revision = None;
        self.guarded.clear();
        self.hidden.clear();
        let instances = s.session.instances();
        let properties = s.session.properties();
        let values = s.session.values();
        for (index, item) in instances.iter().enumerate() {
            let props = item.properties.slice(properties).ok_or(Error::Index)?;
            let (secret, capture) = loom_render::runtime::classification(item.kind, props, values, empty_secret_host);
            if capture {
                if self.guarded.is_empty() { self.guarded.resize(instances.len(), 0); }
                self.guarded[index] = 3;
            }
            if secret {
                if self.hidden.is_empty() { self.hidden.resize(instances.len(), 0); }
                self.hidden[index] = 3;
            }
        }
        if redacting && !self.hidden.is_empty() {
            for (private, cover) in self.hidden.iter_mut().zip(&self.guarded) {
                if *cover == 3 { *private = 3; }
            }
        }
        inherit(&mut self.hidden, |i| instances[i].parent)?;
        if redacting { inherit(&mut self.guarded, |i| instances[i].parent)?; }
        self.revision = Some(key);
        Ok(())
    }
}

pub(super) fn inspect(
    s: &Snapshot<'_, '_>,
    empty_secret_host: bool,
) -> Result<Protection, Error> {
    projection(s, empty_secret_host, false, &mut Coverage::default(), None)
}

pub(super) fn projection(
    s: &Snapshot<'_, '_>,
    empty_secret_host: bool,
    redacting: bool,
    coverage: &mut Coverage,
    previous: Option<&mut Display>,
) -> Result<Protection, Error> {
    if !s.display.is_complete() { return Err(Error::Limit); }
    coverage.update(s, empty_secret_host, redacting)?;
    let mut guarded = s.display.drawing().is_some_and(|drawing| drawing.guarded);
    if !guarded && !coverage.guarded.is_empty() && !s.display.layers.is_empty() {
        if !redacting { inherit(&mut coverage.guarded, |i| s.session.instances()[i].parent)?; }
        for layer in &s.display.layers {
            if layer.opacity > 0. && *coverage.guarded.get(layer.instance as usize).ok_or(Error::Index)? == 3 {
                guarded = true;
                break;
            }
        }
    }
    if redacting && guarded && coverage.guarded.is_empty() { return Err(Error::Resource); }
    let hidden = if redacting && coverage.hidden.is_empty() { &coverage.guarded } else { &coverage.hidden };
    let watched = guarded || !coverage.guarded.is_empty() || !hidden.is_empty();
    if hidden.is_empty() {
        return Ok(Protection { public: None, guarded, watched });
    }
    if s.display.layers.is_empty() && s.display.drawing().is_some() {
        let public = s.display.project(s.layout, previous, |id| hidden.get(id as usize) == Some(&2))
            .filter(|display| !redacting || !display.drawing().is_some_and(|scene| scene.guarded))
            .ok_or(Error::Resource)?;
        return Ok(Protection { public: Some(public), guarded, watched });
    }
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
    Ok(Protection { public, guarded, watched })
}

pub(super) fn snapshot<'a, 'd>(
    s: &Snapshot<'a, 'd>,
    filtered: Option<&'a Display>,
) -> Snapshot<'a, 'd> {
    Snapshot {
        display: filtered.unwrap_or(s.display),
        tooltip: if filtered.is_some() { None } else { s.tooltip },
        edit_menus: if filtered.is_some() { [None, None] } else { s.edit_menus },
        effects: if filtered.is_some() { &[] } else { s.effects },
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
        let classify = |entries: &[(u16, bool, bool)]| loom_render::runtime::classify_properties(entries.iter().copied());
        assert_eq!(classify(&[(164, true, false)]), (false, true));
        assert_eq!(classify(&[(164, true, false), (164, false, false)]), (false, false));
        assert_eq!(classify(&[(241, true, false)]), (true, false));
        assert_eq!(classify(&[(241, true, true)]), (false, false));
        assert_eq!(classify(&[(244, true, false), (244, false, false)]), (false, false));
        assert_eq!(classify(&[(164, true, false), (244, true, false)]), (true, true));
    }
}
