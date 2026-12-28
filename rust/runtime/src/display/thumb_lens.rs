use super::{
    motion::{Paces, Track},
    tab_group::Slide,
};
use crate::{controls::step_slider::LensPose, model::Frame};
use loom_motion::Curve;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThumbGlass {
    pub frame: Frame,
    pub lift: f64,
    pub opacity: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SwitchLook {
    pub command: u32,
    pub glass: ThumbGlass,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThumbLook {
    pub position: f64,
    pub glass: Option<ThumbGlass>,
}

pub(crate) struct ThumbLens {
    glass: Option<Slide>,
    opacity: Track<f64>,
    pub moves: bool,
}

impl Default for ThumbLens {
    fn default() -> Self {
        Self {
            glass: None,
            opacity: Track::new(1.),
            moves: false,
        }
    }
}

impl ThumbLens {
    pub fn is_installed(&self) -> bool {
        self.glass.is_some()
    }

    pub fn aim(&mut self, pose: LensPose, is_animated: bool, now: f64) {
        self.aim_fading(pose, is_animated, "easeOut", now);
    }

    pub fn aim_fading(&mut self, pose: LensPose, is_animated: bool, fade: &str, now: f64) {
        if self.glass.is_none() && !pose.lifted {
            return;
        }
        let lift = f64::from(u8::from(pose.lifted));
        self.glass
            .get_or_insert_with(|| {
                let mut glass = Slide::new(false);
                glass.aim(pose.start, 0., false, now);
                glass
            })
            .aim(pose.frame, lift, is_animated, now);
        let fade = Curve::named(fade, 0.2, 0.);
        self.opacity
            .aim(1. - lift, Paces::of(Some(fade), now), false, now);
    }

    pub fn look(&mut self, now: f64) -> Option<ThumbGlass> {
        let (shown, moves) = self.glass.as_mut()?.look(now);
        self.moves = moves | self.opacity.settle(now);
        if !(self.moves || shown.optics > 0.001) {
            *self = Self::default();
            return None;
        }
        Some(ThumbGlass {
            frame: shown.frame,
            lift: shown.lift,
            opacity: self.opacity.value(now),
        })
    }
}
