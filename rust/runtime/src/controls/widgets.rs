use super::{Point, swift_max, swift_min};

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Kind {
    #[default]
    Other,
    Button,
    Toggle,
    Slider,
    StepSlider,
    Segments,
    Chart,
    ChartPreview,
    ChartLegend,
    PieChart,
    Field,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Control {
    pub kind: Kind,
    pub disabled: bool,
    pub busy: bool,
    pub tap_on_press: bool,
    pub tap: bool,
    pub change: bool,
    pub binding: bool,
    pub long_press: Option<crate::model::ActionId>,
    pub delay: Option<f64>,
    pub mirrored: bool,
    pub vertical: bool,
}

impl Control {
    pub fn interactive(self) -> bool {
        if self.disabled && !self.tap {
            return false;
        }
        match self.kind {
            Kind::Toggle => self.binding || self.tap || self.change,
            Kind::Slider => self.binding || self.change,
            Kind::StepSlider => !self.disabled && (self.binding || self.change),
            Kind::PieChart => true,
            Kind::Segments
            | Kind::Chart
            | Kind::ChartPreview
            | Kind::ChartLegend
            | Kind::Button => !self.disabled,
            _ => self.tap || self.long_press.is_some(),
        }
    }

    pub fn hold_delay(self, fallback: f64) -> Option<f64> {
        let takes_hold = !matches!(
            self.kind,
            Kind::Slider
                | Kind::StepSlider
                | Kind::Segments
                | Kind::Chart
                | Kind::ChartPreview
                | Kind::ChartLegend
        );
        (takes_hold && !self.disabled && self.long_press.is_some())
            .then_some(self.delay.unwrap_or(fallback))
    }

    pub fn can_activate(self) -> bool {
        !self.busy && !(self.kind == Kind::Button && self.disabled)
    }

    pub fn keeps_double_click(self) -> bool {
        matches!(
            self.kind,
            Kind::Field
                | Kind::Segments
                | Kind::StepSlider
                | Kind::Chart
                | Kind::ChartPreview
                | Kind::ChartLegend
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToggleWrite {
    Binding(bool),
    Change(bool),
    Tap,
}

pub fn toggle_write(control: Control, value: bool, allows_change: bool) -> ToggleWrite {
    if control.kind == Kind::Toggle && !control.disabled {
        if control.binding {
            return ToggleWrite::Binding(value);
        }
        if allows_change && control.change {
            return ToggleWrite::Change(value);
        }
    }
    ToggleWrite::Tap
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Release {
    Click,
    Ignore,
    Turn(bool),
}

#[derive(Clone, Copy, Debug)]
pub struct ToggleDrag {
    start: Point,
    initial: bool,
    asked: Option<bool>,
    pub dragged: bool,
    pub side: bool,
    pub offset: f64,
}

impl ToggleDrag {
    pub const RESPONSE: f64 = 0.47;
    pub const DAMPING: f64 = 0.7;
    pub const SETTLING: f64 = 0.9879858824571184;
    pub const LIFT: f64 = 0.2;

    pub fn new(start: Point, shown: bool, value: bool) -> Self {
        Self {
            start,
            initial: shown,
            asked: (shown != value).then_some(shown),
            dragged: false,
            side: shown,
            offset: 0.,
        }
    }

    pub fn move_to(&mut self, point: Point, unit: f64, mirrored: bool) -> bool {
        let dx = (point.x - self.start.x) * if mirrored { -1. } else { 1. };
        self.dragged = self.dragged || dx.hypot(point.y - self.start.y) >= 3.;
        if !self.dragged {
            return false;
        }
        let travel = swift_max(14. * unit, 0.001);
        let position = f64::from(self.initial) + dx / travel;
        self.side = if position == 0.5 {
            self.initial
        } else {
            position > 0.5
        };
        let displacement = (position - f64::from(self.side)) * travel;
        let limit = 3. * unit;
        self.offset = if limit > 0. {
            displacement / (displacement.abs() + limit) * limit
        } else {
            0.
        };
        true
    }

    pub fn release(
        self,
        pressed: Control,
        same_disabled_toggle: bool,
        shown: Option<bool>,
        value: bool,
        attached: bool,
        below: bool,
    ) -> Release {
        if !self.dragged {
            return Release::Click;
        }
        let target = shown.unwrap_or(self.side);
        if pressed.tap_on_press
            || !pressed.can_activate()
            || same_disabled_toggle
            || !attached
            || !below
            || target == self.asked.unwrap_or(value)
        {
            Release::Ignore
        } else {
            Release::Turn(target)
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Slider {
    pub min: f64,
    pub max: f64,
    pub step: Option<f64>,
}

impl Slider {
    pub fn increment(self) -> f64 {
        self.step
            .filter(|s| *s > 0.)
            .unwrap_or((self.max - self.min) / 20.)
    }

    pub fn adjust(self, current: f64, direction: i32) -> Option<f64> {
        self.value(
            current + f64::from(direction) * self.increment(),
            current,
            true,
        )
    }

    pub fn value(self, target: f64, current: f64, relative: bool) -> Option<f64> {
        if !target.is_finite() {
            return None;
        }
        let mut next = swift_max(self.min, swift_min(self.max, target));
        if next > self.min
            && next < self.max
            && let Some(step) = self.step.filter(|s| *s > 0.)
        {
            let snapped = self.min + ((next - self.min) / step).round() * step;
            let tolerance = swift_min(step, self.max - self.min) * 1e-9;
            if self.max - next <= tolerance {
                next = self.max;
            } else if !relative || (snapped - next).abs() <= tolerance {
                next = swift_min(self.max, snapped);
            }
        }
        (next != current).then_some(next)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SelectionChange {
    Keep,
    Clear,
    Move { target: f64, animated: bool },
}

#[derive(Default, Debug)]
pub struct SegmentSelection {
    pub index: Option<usize>,
    pub requested_id: Option<crate::model::StringId>,
    pub followed_position: Option<f64>,
}

impl SegmentSelection {
    pub fn allows_none(value: f64, overlapping: bool) -> bool {
        overlapping || value == -1.
    }

    pub fn index(value: f64, count: usize, overlapping: bool) -> Option<usize> {
        if Self::allows_none(value, overlapping) {
            Self::exact_index(value, count)
        } else {
            Self::nearest_index(value, count)
        }
    }

    pub fn exact_index(value: f64, count: usize) -> Option<usize> {
        let v = value.trunc();
        (v >= 0. && v < count as f64).then_some(v as usize)
    }

    pub fn nearest_index(value: f64, count: usize) -> Option<usize> {
        if value.is_nan() || count == 0 {
            return None;
        }
        Some(if value >= (count - 1) as f64 {
            count - 1
        } else {
            swift_max(0., value) as usize
        })
    }

    pub fn update(
        &mut self,
        next: Option<usize>,
        position: Option<f64>,
        shown: Option<f64>,
        count: usize,
        overlapping: bool,
        content_changed: bool,
    ) -> SelectionChange {
        let clamped = |v| swift_min(swift_max(v, 0.), count.saturating_sub(1) as f64);
        if (next != self.index || overlapping && content_changed) && (overlapping || next.is_some())
        {
            let was_selected = self.index.is_some();
            let moved = position
                .filter(|p| Some(*p) != self.followed_position)
                .map(clamped);
            self.index = next;
            self.requested_id = None;
            self.followed_position = position;
            let Some(index) = next else {
                return SelectionChange::Clear;
            };
            let target = moved.unwrap_or(index as f64);
            return SelectionChange::Move {
                target,
                animated: was_selected && target == index as f64,
            };
        }
        let Some((index, pos)) = next
            .zip(position)
            .filter(|(_, p)| Some(*p) != self.followed_position)
        else {
            return SelectionChange::Keep;
        };
        self.followed_position = Some(pos);
        let target = clamped(pos);
        if Some(target) == shown {
            SelectionChange::Keep
        } else {
            SelectionChange::Move {
                target,
                animated: target == index as f64,
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ToggleChoice {
    pub id: crate::identity::InstanceId,
    pub side: bool,
    stamp: Option<u32>,
}
impl ToggleChoice {
    pub fn new(
        id: crate::identity::InstanceId,
        side: bool,
        controlled: bool,
        disabled: bool,
        pressed_disabled: bool,
    ) -> Option<Self> {
        (!controlled && !disabled && !pressed_disabled).then_some(Self {
            id,
            side,
            stamp: None,
        })
    }
    pub fn outlives_render(&mut self, stamp: u32, value: bool) -> bool {
        if let Some(last) = self.stamp {
            return last == stamp;
        }
        self.stamp = Some(stamp);
        self.side != value
    }
}

#[cfg(test)]
mod toggle_choice_tests {
    use super::ToggleChoice;
    use crate::identity::InstanceId;

    fn choice(side: bool) -> ToggleChoice {
        ToggleChoice::new(InstanceId(7), side, false, false, false).unwrap()
    }

    #[test]
    fn choice_lasts_until_next_render_even_if_only_tint_changed() {
        for value in [false, true] {
            let mut choice = choice(true);
            assert!(choice.outlives_render(7, false));
            assert!(choice.outlives_render(7, false));
            assert!(!choice.outlives_render(8, value));
        }
    }

    #[test]
    fn choice_already_rendered_ends_immediately() {
        assert!(!choice(false).outlives_render(7, false));
        assert!(!choice(true).outlives_render(8, true));
        assert!(choice(false).outlives_render(9, true));
    }

    #[test]
    fn controlled_and_disabled_switches_keep_no_choice() {
        for (controlled, disabled, pressed, keep) in [
            (false, false, false, true),
            (false, false, true, false),
            (false, true, false, false),
            (true, false, false, false),
        ] {
            assert_eq!(
                ToggleChoice::new(InstanceId(7), true, controlled, disabled, pressed).is_some(),
                keep
            );
        }
    }
}
