use crate::{hashing::Map, identity::InstanceId};

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct View {
    pub element: u32,
    pub id: InstanceId,
}

struct Kept<T> {
    element: u32,
    is_drawn: bool,
    state: T,
}

pub(super) struct Remembered<T>(Map<InstanceId, Kept<T>>);

impl<T> Default for Remembered<T> {
    fn default() -> Self {
        Self(Map::default())
    }
}

impl<T> Remembered<T> {
    pub fn begin(&mut self, lives: impl Fn(View) -> bool) {
        self.begin_with(lives, |_| {});
    }

    pub fn begin_with(&mut self, lives: impl Fn(View) -> bool, unseen: impl Fn(&mut T)) {
        self.begin_checked(|view, drawn, state| {
            if drawn { return true; }
            unseen(state);
            lives(view)
        });
    }

    pub fn begin_checked(&mut self, keep: impl Fn(View, bool, &mut T) -> bool) {
        self.0.retain(|&id, kept| {
            keep(View { element: kept.element, id }, std::mem::take(&mut kept.is_drawn), &mut kept.state)
        });
    }

    pub fn of(&mut self, view: View) -> &mut T
    where
        T: Default,
    {
        self.of_new(view, T::default)
    }

    pub fn of_new(&mut self, view: View, new: impl FnOnce() -> T) -> &mut T {
        let kept = self.0.entry(view.id).or_insert_with(|| Kept { element: view.element, is_drawn: true, state: new() });
        (kept.element, kept.is_drawn) = (view.element, true);
        &mut kept.state
    }

    pub fn take(&mut self, view: View) -> Option<T> {
        self.0.remove(&view.id).map(|kept| kept.state)
    }

    pub fn put(&mut self, view: View, state: T) {
        self.0.insert(view.id, Kept { element: view.element, is_drawn: true, state });
    }

    pub fn keep_undrawn(&mut self, id: InstanceId) -> Option<&mut T> {
        let kept = self.0.get_mut(&id)?;
        (!std::mem::replace(&mut kept.is_drawn, true)).then_some(&mut kept.state)
    }

    pub fn is_drawn(&self, id: InstanceId) -> bool {
        self.get_drawn(id).is_some()
    }

    pub fn get_drawn(&self, id: InstanceId) -> Option<&T> {
        self.0.get(&id).filter(|kept| kept.is_drawn).map(|kept| &kept.state)
    }

    pub fn drawn(&self) -> impl Iterator<Item = &T> {
        self.0.values().filter(|kept| kept.is_drawn).map(|kept| &kept.state)
    }

    pub fn get(&self, id: InstanceId) -> Option<&T> {
        self.0.get(&id).map(|kept| &kept.state)
    }

    pub fn get_mut(&mut self, id: InstanceId) -> Option<&mut T> {
        self.0.get_mut(&id).map(|kept| &mut kept.state)
    }

    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.0.values().map(|kept| &kept.state)
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = (InstanceId, &mut T)> {
        self.0.iter_mut().map(|(&id, kept)| (id, &mut kept.state))
    }
}

#[cfg(test)]
#[path = "remembered_tests.rs"]
mod tests;
