use crate::number::{max, min, unit};
use crate::spring::{Spring, SpringStep};

pub fn is_sideways(dx: f64, dy: f64) -> bool {
    dy == 0.0 && dx != 0.0
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SwipeSpring {
    pub value: f64,
    pub velocity: f64,
    pub target: f64,
    pub response: f64,
    pub damping: f64,
}

impl SwipeSpring {
    pub const fn new(response: f64, damping: f64) -> Self {
        Self { value: 0.0, velocity: 0.0, target: 0.0, response, damping }
    }

    pub fn is_at_rest(&self) -> bool {
        (self.value - self.target).abs() < 0.001 && self.velocity.abs() < 0.01
    }

    pub fn snap(&mut self, value: f64) {
        self.value = if value.is_finite() { value } else { 0.0 };
        self.target = self.value;
        self.velocity = 0.0;
    }

    pub fn advance(&mut self, seconds: f64) {
        self.advance_in(&mut Steps::new(seconds));
    }

    fn settle(&mut self) {
        self.snap(self.target);
    }

    fn advance_in(&mut self, steps: &mut Steps) {
        if !(steps.seconds > 0.0 && steps.seconds.is_finite()) {
            return;
        }
        if self.is_at_rest() || !((self.value - self.target).abs() + self.velocity.abs()).is_finite() {
            self.settle();
            return;
        }
        let (distance, velocity) =
            steps.step(self.response, self.damping).apply(self.value - self.target, self.velocity);
        self.value = self.target + distance;
        self.velocity = velocity;
    }
}

pub(crate) struct Steps {
    seconds: f64,
    seen: [Option<(f64, f64, SpringStep)>; 4],
}

impl Steps {
    pub(crate) fn new(seconds: f64) -> Self {
        Self { seconds, seen: [None; 4] }
    }

    fn step(&mut self, response: f64, damping: f64) -> SpringStep {
        let made = || Spring { response: max(0.01, response), damping: max(0.01, damping) }.step(self.seconds);
        for place in &mut self.seen {
            match place {
                Some((known, ratio, step)) if *known == response && *ratio == damping => return *step,
                Some(_) => {}
                None => return place.insert((response, damping, made())).2,
            }
        }
        made()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SwipeParameters {
    pub width: f64,
    pub button_width: f64,
    pub spacing: f64,
    pub edge_inset: f64,
    pub side_inset: f64,
    pub count: usize,
    pub is_destructive: bool,
    pub display_scale: f64,
}

impl Default for SwipeParameters {
    fn default() -> Self {
        Self {
            width: 0.0,
            button_width: 50.0,
            spacing: 10.0,
            edge_inset: 10.0,
            side_inset: 0.0,
            count: 0,
            is_destructive: false,
            display_scale: 2.0,
        }
    }
}

impl SwipeParameters {
    pub fn open_distance(&self) -> f64 {
        if self.count == 0 {
            return 0.0;
        }
        self.side_inset
            + 2.0 * self.edge_inset
            + self.count as f64 * self.button_width
            + (self.count - 1) as f64 * self.spacing
    }

    pub fn confirmation_distance(&self) -> f64 {
        let open = self.open_distance();
        let distance = if self.is_destructive {
            max(open, self.width - 29.0)
        } else {
            min(self.width, max(open + 20.0, self.width * 0.525))
        };
        let scale = max(1.0, self.display_scale);
        (distance * scale).round() / scale
    }

    pub fn armed_distance(&self) -> f64 {
        self.armed_from(self.confirmation_distance())
    }

    fn armed_from(&self, confirmation: f64) -> f64 {
        if self.is_destructive { confirmation } else { max(confirmation, self.width * 0.75) }
    }

    pub fn edge_zone(&self) -> f64 {
        if self.width >= 414.0 {
            90.0
        } else if self.width == 375.0 {
            75.0
        } else {
            50.0
        }
    }

    pub fn edge_fraction(&self, velocity: f64) -> f64 {
        let (low, high) = if self.width >= 414.0 { (0.5, 0.75) } else { (0.66, 0.8) };
        min(high, max(low, velocity.abs() / 2500.0))
    }

    pub fn resisted(&self, distance: f64) -> f64 {
        bent(distance, self.confirmation_distance(), 0.7)
    }

    pub fn unresisted(&self, distance: f64) -> f64 {
        bent(distance, self.confirmation_distance(), 1.0 / 0.7)
    }
}

fn bent(distance: f64, limit: f64, exponent: f64) -> f64 {
    if distance < 0.0 {
        -(-distance).powf(exponent)
    } else if distance > limit {
        limit + (distance - limit).powf(exponent)
    } else {
        distance
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SwipeGeometry {
    pub center: f64,
    pub width: f64,
    pub scale: f64,
    pub opacity: f64,
}

impl SwipeGeometry {
    pub fn at(index: usize, reveal: f64, expansion: f64, parameters: &SwipeParameters) -> Self {
        Reveal::new(reveal, expansion, parameters).button(index)
    }

    pub fn all(reveal: f64, expansion: f64, parameters: &SwipeParameters) -> impl Iterator<Item = Self> {
        let reveal = Reveal::new(reveal, expansion, parameters);
        (0..parameters.count).map(move |index| reveal.button(index))
    }
}

pub(crate) struct Reveal<'a> {
    parameters: &'a SwipeParameters,
    distance: f64,
    consolidation: f64,
    open: f64,
    covered: f64,
}

impl<'a> Reveal<'a> {
    pub(crate) fn new(reveal: f64, expansion: f64, parameters: &'a SwipeParameters) -> Self {
        let distance = max(0.0, reveal);
        let consolidation = if parameters.is_destructive { 0.0 } else { unit(expansion) };
        let open = parameters.open_distance();
        let covered = if distance > open + 0.001 {
            let share = min(1.0, distance / max(1.0, parameters.confirmation_distance()));
            (1.0 - share * 0.7) * (1.0 - consolidation)
        } else {
            0.0
        };
        Self { parameters, distance, consolidation, open, covered }
    }

    pub(crate) fn button(&self, index: usize) -> SwipeGeometry {
        let p = self.parameters;
        let outside = p.side_inset + p.edge_inset + index as f64 * (p.button_width + p.spacing);
        let end = outside + p.button_width + p.edge_inset;
        let start = end - p.button_width + 2.0 * p.spacing;
        let mut scale = min(1.0, max(0.0, (self.distance - start) / max(1.0, end - start)));
        let mut opacity = scale;
        let mut width = p.button_width;
        let mut center = outside + width / 2.0;
        let is_stretched = self.distance > self.open + 0.001;
        if index == 0 {
            let stretched = width + max(0.0, self.distance - self.open);
            let expanded = max(width, self.distance - p.side_inset - 2.0 * p.edge_inset);
            width = stretched + (expanded - stretched) * self.consolidation;
            center = p.side_inset + p.edge_inset + width / 2.0;
            if is_stretched {
                scale = 1.0;
                opacity = 1.0;
            }
        } else if is_stretched {
            center += self.distance - self.open;
            scale = 1.0 - self.consolidation;
            opacity = self.covered;
        }
        SwipeGeometry { center, width, scale, opacity: if opacity < 0.01 { 0.0 } else { opacity } }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwipeState {
    Closed,
    Dragging,
    Settling { open: bool },
    Open,
    Filling,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SwipeButton {
    pub scale: SwipeSpring,
    pub opacity: SwipeSpring,
}

#[derive(Clone, Debug)]
pub struct SwipeMotion {
    parameters: SwipeParameters,
    state: SwipeState,
    is_armed: bool,
    refresh_buttons: bool,
    body: SwipeSpring,
    surface: SwipeSpring,
    surface_opacity: SwipeSpring,
    expansion: SwipeSpring,
    buttons: Vec<SwipeButton>,
    initial: f64,
    confirmation_adjustment: f64,
    origin_adjustment: f64,
    continues_spring: bool,
    last_finger_target: Option<f64>,
}

impl Default for SwipeMotion {
    fn default() -> Self {
        Self::resting(SwipeParameters::default(), Vec::new())
    }
}

impl SwipeMotion {
    fn resting(parameters: SwipeParameters, buttons: Vec<SwipeButton>) -> Self {
        Self {
            parameters,
            state: SwipeState::Closed,
            is_armed: false,
            refresh_buttons: false,
            body: SwipeSpring::new(0.5, 1.0),
            surface: SwipeSpring::new(0.66, 0.95),
            surface_opacity: SwipeSpring::new(0.66, 0.95),
            expansion: SwipeSpring::new(0.5, 1.0),
            buttons,
            initial: 0.0,
            confirmation_adjustment: 0.0,
            origin_adjustment: 0.0,
            continues_spring: false,
            last_finger_target: None,
        }
    }

    pub fn parameters(&self) -> &SwipeParameters {
        &self.parameters
    }

    pub fn state(&self) -> SwipeState {
        self.state
    }

    pub fn is_armed(&self) -> bool {
        self.is_armed
    }

    pub fn body(&self) -> &SwipeSpring {
        &self.body
    }

    pub fn surface(&self) -> &SwipeSpring {
        &self.surface
    }

    pub fn surface_opacity(&self) -> &SwipeSpring {
        &self.surface_opacity
    }

    pub fn expansion(&self) -> &SwipeSpring {
        &self.expansion
    }

    pub fn buttons(&self) -> &[SwipeButton] {
        &self.buttons
    }

    pub fn is_at_rest(&self) -> bool {
        self.body.is_at_rest()
            && self.surface.is_at_rest()
            && self.surface_opacity.is_at_rest()
            && self.expansion.is_at_rest()
            && self.buttons.iter().all(|button| button.scale.is_at_rest() && button.opacity.is_at_rest())
    }

    pub fn wants_open(&self) -> bool {
        self.state == SwipeState::Dragging || self.body.target > 0.0
    }

    pub fn is_expanded(&self) -> bool {
        self.is_armed || self.state == SwipeState::Filling
    }

    pub fn configure(&mut self, parameters: SwipeParameters) {
        self.parameters = parameters;
        if self.buttons.len() != parameters.count {
            self.buttons.clear();
            let button = SwipeButton { scale: SwipeSpring::new(0.5, 0.7), opacity: SwipeSpring::new(0.5, 1.0) };
            self.buttons.resize(parameters.count, button);
        }
        self.retarget_buttons();
    }

    pub fn begin(&mut self, highlight: f64) {
        let is_settling = matches!(self.state, SwipeState::Settling { .. })
            && ((self.body.value - self.body.target).abs() > 0.5 || self.body.velocity.abs() > 5.0);
        self.continues_spring = is_settling;
        let confirmation = self.parameters.confirmation_distance();
        let advance = if self.state == SwipeState::Filling {
            0.0
        } else {
            self.parameters.armed_from(confirmation) - confirmation
        };
        let position = self.body.value - advance * self.expansion.value;
        self.initial = bent(position, confirmation, 1.0 / 0.7);
        self.origin_adjustment = if is_settling {
            bent(self.body.target - advance * self.expansion.target, confirmation, 1.0 / 0.7) - self.initial
        } else {
            0.0
        };
        self.confirmation_adjustment = 0.0;
        self.last_finger_target = None;
        self.is_armed = false;
        self.state = SwipeState::Dragging;
        self.refresh_buttons = true;
        self.surface.target = 1.0;
        if highlight > self.surface_opacity.value {
            self.surface_opacity.snap(highlight);
        }
        self.surface_opacity.target = 1.0;
    }

    pub fn change(&mut self, translation: f64, velocity: f64, distance_from_commit_edge: f64, reduce_motion: bool) {
        if self.state != SwipeState::Dragging {
            return;
        }
        let mut proposed = self.initial + translation + self.origin_adjustment + self.confirmation_adjustment;
        let confirmation = self.parameters.confirmation_distance();
        let mut armed = proposed >= confirmation;
        if !armed
            && proposed > confirmation * self.parameters.edge_fraction(velocity)
            && distance_from_commit_edge < self.parameters.edge_zone()
        {
            armed = true;
            if self.confirmation_adjustment == 0.0 {
                self.confirmation_adjustment = confirmation - proposed;
                proposed = confirmation;
            }
        }
        self.is_armed = armed;
        if armed && !reduce_motion {
            self.continues_spring = true;
        }
        let finger = bent(proposed, confirmation, 0.7);
        let target = finger + if armed { self.parameters.armed_from(confirmation) - confirmation } else { 0.0 };
        if (armed || self.continues_spring) && !reduce_motion {
            if let Some(last) = self.last_finger_target {
                self.body.value += finger - last;
            }
            self.body.target = target;
        } else {
            self.body.snap(target);
        }
        self.last_finger_target = Some(finger);
        self.retarget_buttons();
        if reduce_motion {
            self.snap_to_targets();
        }
    }

    pub fn end(&mut self, translation: f64, velocity: f64, cancelled: bool, animated: bool) -> bool {
        if self.state != SwipeState::Dragging {
            return false;
        }
        let commit = !cancelled && self.is_armed;
        let open_distance = self.parameters.open_distance();
        let open = commit
            || if velocity.abs() > 50.0 {
                velocity > 50.0
            } else {
                self.initial + translation + self.origin_adjustment > open_distance / 2.0
            };
        self.settle(if open { open_distance } else { 0.0 }, velocity, animated, false);
        commit
    }

    pub fn settle(&mut self, target: f64, velocity: f64, animated: bool, filling: bool) {
        self.state = if filling { SwipeState::Filling } else { SwipeState::Settling { open: target > 0.0 } };
        self.is_armed = false;
        self.continues_spring = false;
        self.body.target = target;
        self.body.velocity = Self::transferred_velocity(velocity, self.body.value, target);
        self.surface.target = if target > 0.0 { 1.0 } else { 0.0 };
        self.surface_opacity.target = self.surface.target;
        self.retarget_buttons();
        if !animated {
            self.finish();
        }
    }

    pub fn transferred_velocity(velocity: f64, position: f64, target: f64) -> f64 {
        let remaining = target - position;
        if remaining.abs() > 0.000001 { min(100.0, max(0.0, velocity / remaining)) * remaining } else { 0.0 }
    }

    fn retarget_buttons(&mut self) {
        self.refresh_buttons = !self.body.target.is_finite();
        self.expansion.target = if self.is_expanded() { 1.0 } else { 0.0 };
        if self.buttons.is_empty() {
            return;
        }
        let response = if self.state == SwipeState::Dragging { 0.25 } else { 0.5 };
        let reveal = Reveal::new(self.body.target, self.expansion.target, &self.parameters);
        for (index, button) in self.buttons.iter_mut().enumerate() {
            let geometry = reveal.button(index);
            self.refresh_buttons |= !geometry.scale.is_finite() || !geometry.opacity.is_finite();
            button.scale.target = geometry.scale;
            button.opacity.target = geometry.opacity;
            button.opacity.response = response;
        }
    }

    pub fn snap_to_targets(&mut self) {
        self.body.settle();
        self.surface.settle();
        self.surface_opacity.settle();
        self.expansion.settle();
        for button in &mut self.buttons {
            button.scale.settle();
            button.opacity.settle();
        }
    }

    pub fn advance(&mut self, seconds: f64) {
        self.advance_in(&mut Steps::new(seconds));
    }

    pub(crate) fn advance_in(&mut self, steps: &mut Steps) {
        if self.state != SwipeState::Dragging || self.is_armed || self.continues_spring {
            self.body.advance_in(steps);
        }
        self.surface.advance_in(steps);
        self.surface_opacity.advance_in(steps);
        if self.refresh_buttons {
            self.retarget_buttons();
        }
        self.expansion.advance_in(steps);
        for button in &mut self.buttons {
            button.scale.advance_in(steps);
            button.opacity.advance_in(steps);
        }
        if self.is_at_rest() {
            self.finish();
        }
    }

    fn finish(&mut self) {
        self.snap_to_targets();
        if let SwipeState::Settling { open } = self.state {
            self.state = if open { SwipeState::Open } else { SwipeState::Closed };
        }
    }

    pub fn reset(&mut self) {
        let mut buttons = std::mem::take(&mut self.buttons);
        buttons.clear();
        *self = Self::resting(self.parameters, buttons);
        self.configure(self.parameters);
    }
}
