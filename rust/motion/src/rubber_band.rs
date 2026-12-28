use crate::number::{max, min};

const HEIGHT_TOLERANCE: f64 = 0.0001;
const UNBOUNDED_GROWTH: f64 = 998.999_999_999_999_1;
const LINEAR_FACTOR: f64 = 20.0;
const UNRESISTED_TICK_LIMIT: f64 = 40.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BandGeometry {
    pub document_origin: f64,
    pub document_height: f64,
    pub clip_height: f64,
    pub constrained_origin: f64,
}

impl BandGeometry {
    pub const fn new(document_height: f64, clip_height: f64) -> Self {
        Self { document_origin: 0.0, document_height, clip_height, constrained_origin: 0.0 }
    }

    pub fn between(minimum: f64, maximum: f64, clip_height: f64) -> Self {
        Self {
            document_origin: minimum,
            document_height: max(maximum - minimum, 0.0) + clip_height,
            clip_height,
            constrained_origin: minimum,
        }
    }

    pub fn stretch(&self, position: f64) -> f64 {
        let (top, height) = if self.document_height > self.clip_height + HEIGHT_TOLERANCE {
            (self.document_origin, self.document_height)
        } else {
            (self.constrained_origin, self.clip_height)
        };
        let end = position + self.clip_height;
        let shared_top = max(position, top);
        let shared_end = min(end, top + height);
        let (mut edge, mut extent) = (top, height);
        if shared_end > shared_top {
            let shared = shared_end - shared_top;
            if shared_top == position && shared == self.clip_height {
                return 0.0;
            }
            if shared != 0.0 {
                (edge, extent) = (shared_top, shared);
            }
        }
        -if position < edge { edge - position } else { (extent + edge) - end }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RubberBand {
    pub geometry: BandGeometry,
    pub coefficient: f64,
    pub points_per_pixel: f64,
    position: f64,
    overflow: f64,
    filtered_delta: f64,
    filtered_velocity: f64,
    is_stretched: bool,
}

impl RubberBand {
    pub const TRACKPAD_COEFFICIENT: f64 = 0.075;
    pub const POINTS_PER_PIXEL: f64 = 0.5;

    pub fn new(geometry: BandGeometry, position: f64) -> Self {
        Self {
            geometry,
            coefficient: Self::TRACKPAD_COEFFICIENT,
            points_per_pixel: Self::POINTS_PER_PIXEL,
            position,
            overflow: 0.0,
            filtered_delta: 0.0,
            filtered_velocity: 0.0,
            is_stretched: false,
        }
    }

    #[inline]
    pub fn position(&self) -> f64 {
        self.position
    }

    pub fn overflow(&self) -> f64 {
        self.overflow
    }

    pub fn filtered_delta(&self) -> f64 {
        self.filtered_delta
    }

    pub fn filtered_velocity(&self) -> f64 {
        self.filtered_velocity
    }

    pub fn is_stretched(&self) -> bool {
        self.is_stretched
    }

    pub fn stretch(&self) -> f64 {
        self.geometry.stretch(self.position)
    }

    pub fn set_position(&mut self, position: f64) {
        self.position = position;
        self.filtered_delta = 0.0;
        self.filtered_velocity = 0.0;
    }

    pub fn reset(&mut self) {
        self.filtered_delta = 0.0;
        self.filtered_velocity = 0.0;
        self.overflow = 0.0;
    }

    #[inline]
    pub fn synchronize(&mut self, origin: f64, geometry: BandGeometry, delta: [f64; 2], velocity: f64) -> bool {
        self.set_position(origin);
        self.geometry = geometry;
        if delta == [0.0, 0.0] {
            return false;
        }
        self.add_delta(delta[1], velocity);
        true
    }

    #[inline]
    pub fn add_delta(&mut self, delta: f64, velocity: f64) {
        let mut moved = delta + 0.0 + self.overflow;
        self.overflow = 0.0;
        let threshold = self.points_per_pixel;
        let current = self.geometry.stretch(self.position);
        let was_stretched = current.abs() >= threshold;
        let mut stretches = was_stretched;
        if !was_stretched {
            let proposed = self.geometry.stretch(self.position - moved);
            if proposed != 0.0 {
                let inside = proposed + moved;
                if inside.abs() >= threshold {
                    self.overflow = moved - inside;
                    moved = inside;
                } else {
                    stretches = moved > 0.0
                        || cfg!(any(target_os = "linux", target_os = "windows")) && moved.abs() > UNRESISTED_TICK_LIMIT;
                }
            }
        }
        self.is_stretched = false;
        if stretches {
            let raw = self.raw_stretch(current) - moved;
            let exact = self.shown_stretch(raw);
            let next = if moved > 0.0 { exact.ceil() } else { exact.floor() };
            self.overflow = self.raw_stretch(next) - raw;
            moved = current - next;
            self.is_stretched = was_stretched || moved.abs() > threshold;
        }
        self.position -= moved;
        self.filtered_delta -= moved;
        self.filtered_velocity = if moved == 0.0 && delta != 0.0 { -0.0 } else { -(velocity + 0.0) };
    }

    fn raw_stretch(&self, stretch: f64) -> f64 {
        let length = self.geometry.clip_height;
        if min(length, self.coefficient) <= 0.0 {
            return stretch * LINEAR_FACTOR;
        }
        let ratio = stretch.abs() / length;
        let growth = if ratio < 1.0 { 1.0 / (1.0 - ratio) - 1.0 } else { UNBOUNDED_GROWTH };
        let growth = if stretch < 0.0 { -growth } else { growth };
        length * growth / self.coefficient
    }

    fn shown_stretch(&self, raw: f64) -> f64 {
        let length = self.geometry.clip_height;
        if length.is_nan() || length <= 0.0 {
            return raw / LINEAR_FACTOR;
        }
        let share = 1.0 - 1.0 / (self.coefficient * raw.abs() / length + 1.0);
        length * if raw < 0.0 { -share } else { share }
    }
}
