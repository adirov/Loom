use super::{Arc, Effects, Mixing};

#[derive(Default)]
pub(crate) struct EffectTable {
    elements: Vec<Option<Arc<Effects>>>,
    active: usize,
    cuts: usize,
    ties: usize,
    cubes: usize,
    scroll_paths: usize,
    pies: usize,
    tilts: usize,
    theme_wallpapers: usize,
}

fn cuts(effects: &Effects) -> bool {
    matches!(
        effects.mixing,
        Some(Mixing::Copy | Mixing::SourceOut | Mixing::DestinationOut)
    )
}

fn ties(effects: &Effects) -> bool {
    effects.soft().is_some() || effects.links().is_some()
}

impl EffectTable {
    pub(crate) fn get(&self, &element: &u32) -> Option<&Arc<Effects>> {
        self.elements.get(element as usize)?.as_ref()
    }

    pub(crate) fn cuts(&self, element: u32) -> bool {
        self.cuts > 0 && self.get(&element).is_some_and(|effects| cuts(effects))
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.active == 0
    }

    pub(super) fn has_cuts(&self) -> bool {
        self.cuts != 0
    }

    pub(super) fn has_ties(&self) -> bool {
        self.ties != 0
    }

    pub(crate) fn has_cubes(&self) -> bool {
        self.cubes != 0
    }

    pub(crate) fn scroll_paths(&self) -> Vec<u32> {
        if !self.has_scroll_paths() {
            return Vec::new();
        }
        let has_path = |effects: &Option<Arc<Effects>>| effects.as_ref().is_some_and(|effects| effects.scroll_path().is_some());
        (0..).zip(&self.elements).filter(|(_, effects)| has_path(effects)).map(|(element, _)| element).collect()
    }

    pub(crate) fn has_scroll_paths(&self) -> bool {
        self.scroll_paths != 0
    }

    pub(crate) fn has_theme_wallpaper(&self) -> bool { self.theme_wallpapers != 0 }

    pub(crate) fn has_pies(&self) -> bool {
        self.pies != 0
    }

    pub(crate) fn has_tilts(&self) -> bool {
        self.tilts != 0
    }

    pub(crate) fn insert(&mut self, element: u32, effects: Arc<Effects>) {
        let index = element as usize;
        if index >= self.elements.len() {
            self.elements.resize(index + 1, None);
        }
        self.cuts += usize::from(cuts(&effects));
        self.ties += usize::from(ties(&effects));
        self.cubes += usize::from(effects.cube().is_some());
        self.scroll_paths += usize::from(effects.scroll_path().is_some());
        self.pies += usize::from(effects.pie().is_some());
        self.tilts += usize::from(effects.tilt().is_some());
        self.theme_wallpapers += usize::from(effects.wallpaper().is_some_and(|w| w.reads_theme()));
        if let Some(old) = self.elements[index].replace(effects) {
            self.subtract(&old);
        } else {
            self.active += 1;
        }
    }

    fn subtract(&mut self, old: &Effects) {
        self.cuts -= usize::from(cuts(old));
        self.ties -= usize::from(ties(old));
        self.cubes -= usize::from(old.cube().is_some());
        self.scroll_paths -= usize::from(old.scroll_path().is_some());
        self.pies -= usize::from(old.pie().is_some());
        self.tilts -= usize::from(old.tilt().is_some());
        self.theme_wallpapers -= usize::from(old.wallpaper().is_some_and(|w| w.reads_theme()));
    }

    pub(crate) fn remove(&mut self, &element: &u32) -> Option<Arc<Effects>> {
        let old = self.elements.get_mut(element as usize)?.take()?;
        self.subtract(&old);
        self.active -= 1;
        Some(old)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reused_elements_track_only_live_cutouts() {
        let mut table = EffectTable::default();
        let effect = |mixing| {
            Arc::new(Effects {
                mixing,
                ..Default::default()
            })
        };
        assert!(table.get(&9).is_none());
        for kind in [Mixing::Copy, Mixing::SourceOut, Mixing::DestinationOut] {
            table.insert(9, effect(Some(kind)));
            assert!(table.has_cuts());
            assert!(table.get(&8).is_none());
            assert_eq!(table.get(&9).unwrap().mixing, Some(kind));
            table.insert(1, effect(Some(kind)));
            table.insert(9, effect(None));
            assert!(table.has_cuts());
            assert!(table.remove(&1).is_some());
            assert!(table.remove(&1).is_none());
            assert!(!table.has_cuts());
            assert!(!table.is_empty());
            table.remove(&9);
            assert!(table.is_empty());
        }
    }
}
