mod colors;
pub use colors::recolor_animation;
use crate::display::Departure;
use loom_motion::{
    element_transition::Pose,
    exit_order::{Followers, Leaving},
    retiring::{Draw, Retiring},
};

pub struct HostedExit<T> {
    id: u64,
    motion: Retiring<T>,
}

impl<T> HostedExit<T> {
    pub fn start(departure: Departure, value: T, now: f64) -> Option<Self> {
        let id = departure.element.0;
        let retired = departure.retain(value, now)?;
        let mut motion = Retiring::default();
        motion.keep(
            Leaving {
                element: id,
                followers: Followers::from(Default::default(), 0),
                moved: false,
                lifted: Vec::new(),
            },
            retired,
        );
        Some(Self { id, motion })
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub(crate) fn moving(&self) -> Option<(&loom_motion::element_transition::Moving, &T)> {
        self.motion.moving(self.id)
    }

    pub fn sample(&mut self, now: f64, mut render: impl FnMut(&T, Pose)) -> bool {
        if !self
            .motion
            .begin(now, &[], false, |_| 0., |_| Default::default())
        {
            return false;
        }
        self.motion.draw(now, &[], |draw| {
            if let Draw::Retired { visual, pose, .. } = draw {
                render(visual, pose);
            }
        });
        true
    }
}
