pub struct Keyboard {
    session: u32,
    waits: bool,
    asked: bool,
}

#[derive(Debug, PartialEq)]
pub enum Action {
    Wait,
    Show,
    Sync,
}

impl Keyboard {
    pub const fn new() -> Self {
        Self { session: 0, waits: false, asked: false }
    }

    pub fn publish(&mut self, session: u32, waits: bool, asked: bool) {
        self.asked = asked || (self.session == session && self.asked);
        (self.session, self.waits) = (session, waits);
    }

    pub fn opens_on_touch(&self) -> bool {
        !self.waits
    }

    pub fn follow(&mut self, is_new: bool) -> Action {
        match (is_new, self.waits, std::mem::take(&mut self.asked)) {
            (true, true, false) => Action::Wait,
            (false, _, true) => Action::Show,
            _ => Action::Sync,
        }
    }
}
