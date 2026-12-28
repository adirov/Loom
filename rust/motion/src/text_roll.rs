use crate::{
    ContentPose,
    counter_roll::{LEAST_SCALE, RISE},
};

const MOST_DIGITS: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RollingDigit {
    pub byte: usize,
    pub steps: u32,
}

impl RollingDigit {
    pub fn all(
        text: &str,
        is_picture: impl Fn(usize) -> bool,
        turns: u32,
    ) -> Option<Vec<RollingDigit>> {
        let (mut byte, mut before) = (0, 0u32);
        let mut found = Vec::new();
        for character in loom_strings::characters(text) {
            let at = byte;
            byte += character.len();
            let &[code @ b'0'..=b'9'] = character.as_bytes() else {
                continue;
            };
            if is_picture(at) {
                continue;
            }
            if found.len() == MOST_DIGITS {
                return None;
            }
            let value = u32::from(code - b'0');
            before = (before * 10 + value).min(1_000_000);
            found.push(Self {
                byte: at,
                steps: value + 10 * turns.min(before / 10),
            });
        }
        (!found.is_empty()).then_some(found)
    }

    pub fn shown(self, progress: f64) -> impl Iterator<Item = (u32, ContentPose)> {
        let position = progress * f64::from(self.steps);
        let step = |at: f64| at.clamp(0., f64::from(self.steps)) as u32;
        (step(position.floor())..=step(position.ceil())).filter_map(move |step| {
            let pose = Self::pose(step, position);
            (pose.opacity > 0.).then_some((step % 10, pose))
        })
    }

    pub fn pose(step: u32, position: f64) -> ContentPose {
        let distance = f64::from(step) - position;
        let amount = distance.abs().min(1.);
        ContentPose {
            offset: distance.clamp(-1., 1.) * RISE,
            scale: 1. - (1. - LEAST_SCALE) * amount,
            opacity: f64::from((1. - amount) as f32),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str, turns: u32) -> Vec<(usize, u32)> {
        let digits = RollingDigit::all(text, |_| false, turns).unwrap_or_default();
        digits.iter().map(|digit| (digit.byte, digit.steps)).collect()
    }

    #[test]
    fn only_separate_digits_roll_and_later_ones_turn_more_often() {
        assert_eq!(found("$1,2", 0), [(1, 1), (3, 2)]);
        assert_eq!(found("👋 7", 2), [(5, 7)]);
        assert_eq!(found("1\u{fe0f}\u{20e3}3", 2), [(7, 3)]);
        assert_eq!(found("٣ x", 2), []);
        assert_eq!(found("1234", 2), [(0, 1), (1, 12), (2, 23), (3, 24)]);
        assert_eq!(found("0.05", 2), [(0, 0), (2, 0), (3, 5)]);
        assert_eq!(found(&"7".repeat(32), 5).len(), 32);
        assert_eq!(found(&"7".repeat(33), 5), []);
        let digits = RollingDigit::all("45", |byte| byte == 0, 2).unwrap();
        assert_eq!(digits, [RollingDigit { byte: 1, steps: 5 }]);
    }

    #[test]
    fn a_digit_shows_the_two_steps_around_its_position() {
        let digit = RollingDigit { byte: 0, steps: 13 };
        let shown = |progress| digit.shown(progress).collect::<Vec<_>>();
        assert_eq!(shown(0.), [(0, ContentPose::REST)]);
        assert_eq!(shown(1.), [(3, ContentPose::REST)]);
        let [(old, leaving), (new, coming)] = shown(0.5)[..] else {
            panic!("two steps")
        };
        assert_eq!((old, new), (6, 7));
        assert_eq!((leaving.offset, coming.offset), (-0.3, 0.3));
        assert_eq!((leaving.scale, leaving.opacity), (0.65, 0.5));
        assert_eq!((coming.scale, coming.opacity), (0.65, 0.5));
        assert_eq!(shown(1.2), []);
    }
}
