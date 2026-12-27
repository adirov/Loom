use super::{
    Grid, Rgba, Shell, Step, Theme, effects::Fields, infinite::arc_path, motion::FRAME, scene::Pen,
};
use crate::{
    identity::InstanceId,
    model::{Frame, Value},
    session::EvaluatedProperty,
    values::{Result, Values},
};
use loom_motion::{
    FireTimer, FireTimerBlend, FireTimerGeometry, FireTimerSparksSimulation, PaceInput, Point,
    Size, fire_angle, fire_delay, fire_share, spark_diameter, sparks,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TimerEvent {
    pub instance: u32,
    pub id: InstanceId,
    pub event: &'static str,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Timer {
    deadline: f64,
    timeout: f64,
    paused: bool,
    markers: bool,
    has_change: bool,
    width: f64,
    disc: f64,
    colors: Vec<Rgba>,
}

#[derive(Default)]
struct ParticleRandom(u64);

impl ParticleRandom {
    fn unit(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 11) as f64 / (1_u64 << 53) as f64
    }
}

#[derive(Default)]
pub(super) struct Motion {
    state: FireTimer,
    overlay: Option<FireTimerSparksSimulation>,
    startup_spark_time: Option<f64>,
    random: ParticleRandom,
    pub drawn: bool,
}

impl Timer {
    pub fn read(
        values: Values<'_>,
        props: &[EvaluatedProperty],
        theme: &mut Theme,
    ) -> Result<Self> {
        let get = |key| {
            props
                .iter()
                .rev()
                .find(|p| p.key == key && p.action.is_none())
                .map_or(Value::Null, |p| p.value)
        };
        let has_change = props.iter().any(|p| p.key == 36 && p.action.is_some());
        let number = |key| values.double(get(key)).filter(|x| x.is_finite());
        let mut colors = Vec::new();
        if let Value::List(range) = get(65) {
            let fields = Fields {
                values,
                record: Value::Null,
            };
            for &item in values.list(range)? {
                if let Some(ink) = fields.ink(item, theme)?.shown() {
                    colors.push(theme.rgba(ink));
                    if colors.len() == 16 {
                        break;
                    }
                }
            }
        }
        Ok(Self {
            deadline: values.double(get(30)).filter(|x| !x.is_nan()).unwrap_or_default(),
            timeout: number(32).unwrap_or_default(),
            paused: values.truth(get(168))?,
            markers: values.truth(get(66))?,
            has_change,
            width: line_width(values.double(get(119))),
            disc: disc(number(124).unwrap_or_default()),
            colors,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        motion: &mut Motion,
        instance: u32,
        id: InstanceId,
        trusted: bool,
        frame: Frame,
        now: f64,
        wall: f64,
        grid: Grid,
        fallback: Rgba,
        pen: &mut Pen<'_>,
    ) {
        let state = motion.sample(self, wall);
        if self.has_change {
            let events = motion.events(wall);
            if events.half {
                pen.into.timer_events.push(TimerEvent { instance, id, event: "half" });
            }
            if events.timeout {
                pen.into.timer_events.push(TimerEvent { instance, id, event: "timeout" });
            }
        }
        let blend = if self.colors.is_empty() {
            FireTimerBlend::new(vec![Some(fallback)])
        } else {
            FireTimerBlend::new(self.colors.iter().copied().map(Some).collect())
        };
        let color = FireTimerBlend::progress(self.deadline, self.timeout, wall)
            .and_then(|t| blend.at(t).1)
            .or_else(|| self.colors.first().copied())
            .unwrap_or(fallback);
        if self.disc > 0. {
            circle(disc_frame(frame, self.disc), color, pen);
        }
        let Some((geometry, ring)) = ring_box(frame, self.width, state.is_timed()) else {
            motion.stop_overlay();
            return;
        };
        let left = state.remaining(wall);
        let share = fire_share(left, self.timeout);
        if share > 0. {
            let (from, to) = (fire_angle(share), 1.5 * std::f64::consts::PI);
            let arc = pen.trace(|tracer| arc_path(ring, geometry.radius, from, to, tracer));
            pen.round_stroke(ring, arc, self.width, color);
        }
        let d = spark_diameter(self.width);
        let draw_spark = |position: Point, opacity: f64, pen: &mut Pen<'_>| {
            let mut ink = color;
            ink[3] *= opacity;
            circle(
                Frame {
                    x: ring.x + position.x - d / 2.,
                    y: ring.y + position.y - d / 2.,
                    width: d,
                    height: d,
                },
                ink,
                pen,
            );
        };
        if self.markers && trusted && state.is_counting() && left > 0. {
            let spark_time = motion.advance(&geometry, share, now);
            if let Some(overlay) = &motion.overlay {
                for particle in &overlay.particles {
                    draw_spark(particle.position, particle.opacity(spark_time), pen);
                }
            }
            if share < 0.99 {
                pen.again(FRAME);
            }
        } else {
            motion.stop_overlay();
            if state.is_counting() {
                let mut particles = Vec::new();
                sparks(&geometry, self.timeout, left, &mut particles);
                for spark in &particles {
                    draw_spark(spark.position, spark.opacity, pen);
                }
                if !self.paused && !particles.is_empty() {
                    pen.again(FRAME);
                }
            }
        }
        if state.is_counting()
            && !self.paused
            && let Some(delay) = fire_delay(&PaceInput {
                remaining: left,
                timeout: self.timeout,
                radius: geometry.radius,
                scale: grid.backing,
                wall,
                color_count: blend.count(),
                per_second_step: blend.redraw_step(),
            })
        {
            pen.again(delay);
        }
        if self.has_change && let Some(due) = motion.due(wall) {
            pen.again((due - wall).max(0.));
        }
    }
}

impl Motion {
    pub fn sample(&mut self, timer: &Timer, wall: f64) -> FireTimer {
        self.drawn = true;
        self.state
            .set(timer.deadline, timer.timeout, timer.paused, false, wall);
        self.state
    }

    fn events(&mut self, wall: f64) -> loom_motion::FireTimerEvents {
        self.state.events(wall, true)
    }

    fn due(&self, wall: f64) -> Option<f64> {
        self.state.due(wall, true)
    }

    fn advance(&mut self, geometry: &FireTimerGeometry, share: f64, time: f64) -> f64 {
        let at_startup_clamp = share == 0.99;
        if at_startup_clamp && let Some(startup) = self.startup_spark_time {
            return startup;
        }
        let angle = fire_angle(share);
        let head = geometry.head(angle);
        let random = &mut self.random;
        let overlay = self.overlay.get_or_insert_with(FireTimerSparksSimulation::default);
        overlay.advance_unit(time, head, angle, || random.unit());
        self.startup_spark_time = at_startup_clamp.then_some(time);
        time
    }

    fn stop_overlay(&mut self) {
        self.overlay = None;
        self.startup_spark_time = None;
    }
}

fn circle(frame: Frame, color: Rgba, pen: &mut Pen<'_>) {
    pen.put(Step::Fill {
        shell: Shell {
            frame,
            radii: [frame.width / 2.; 4],
            smooth: false,
        },
        color,
    });
}

pub(super) fn wall() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}
fn disc_frame(frame: Frame, disc: f64) -> Frame {
    Frame {
        x: frame.x + ((frame.width - disc) / 2.).round(),
        y: frame.y + ((frame.height - disc) / 2.).round(),
        width: disc,
        height: disc,
    }
}

fn line_width(width: Option<f64>) -> f64 {
    let width = width.unwrap_or(2.);
    if width.is_nan() {
        return 0.;
    }
    width.min(64.)
}

fn disc(inset: f64) -> f64 {
    if inset.is_finite() {
        inset.clamp(0., 4096.)
    } else {
        0.
    }
}

fn ring_box(frame: Frame, width: f64, timed: bool) -> Option<(FireTimerGeometry, Frame)> {
    if !timed || !width.is_finite() || width <= 0. {
        return None;
    }
    let geometry = FireTimerGeometry::new(
        Size {
            width: frame.width,
            height: frame.height,
        },
        width,
    );
    if geometry.side <= width {
        return None;
    }
    Some((
        geometry,
        Frame {
            x: frame.x + geometry.origin.x,
            y: frame.y + geometry.origin.y,
            width: geometry.side,
            height: geometry.side,
        },
    ))
}

#[cfg(test)]
#[allow(non_snake_case)]
mod tests {
    use super::*;

    #[test]
    fn testDiscAndStroke() {
        for inset in [f64::NAN, f64::INFINITY, -1.] {
            assert_eq!(disc(inset), 0.);
        }
        assert_eq!(disc(5000.), 4096.);
        assert_eq!(disc(12.), 12.);
        assert_eq!(line_width(None), 2.);
        assert_eq!(line_width(Some(100.)), 64.);
        assert_eq!(line_width(Some(3.)), 3.);
        let frame = Frame {
            width: 51.,
            height: 41.,
            ..Frame::default()
        };
        assert_eq!(
            disc_frame(frame, 12.),
            Frame {
                x: 20.,
                y: 15.,
                width: 12.,
                height: 12.
            }
        );
    }

    #[test]
    fn testRingUsesExactStrokeAfterConfiguration() {
        let frame = Frame {
            width: 101.,
            height: 120.,
            ..Frame::default()
        };
        assert!(ring_box(frame, 2., false).is_none());
        for width in [f64::NAN, f64::INFINITY, -1., 0., 100., 101.] {
            assert!(ring_box(frame, width, true).is_none());
        }
        let (geometry, bounds) = ring_box(frame, 70., true).unwrap();
        assert_eq!(
            geometry,
            FireTimerGeometry::new(
                Size {
                    width: 101.,
                    height: 120.
                },
                70.
            )
        );
        assert_eq!(
            bounds,
            Frame {
                x: 1.,
                y: 10.,
                width: 100.,
                height: 100.
            }
        );
    }

    fn base_timer() -> Timer {
        Timer {
            deadline: 110.,
            timeout: 10.,
            paused: false,
            markers: false,
            has_change: false,
            width: 2.,
            disc: 0.,
            colors: vec![[1., 0.5, 0., 1.]],
        }
    }

    #[test]
    fn testInfiniteDeadlineDrawsRingWithoutSparksOrWake() {
        let mut timer = base_timer();
        timer.deadline = f64::INFINITY;
        let mut motion = Motion::default();
        let mut scene = super::super::Scene::default();
        let frame = Frame { width: 40., height: 40., ..Frame::default() };
        let mut pen = scene.pen(0, 0);
        timer.draw(&mut motion, 0, InstanceId(1), true, frame, 0., 100., Grid::default(), [1., 1., 1., 1.], &mut pen);
        let paths = scene.commands.iter().filter(|c| matches!(c.step, Step::Path { .. })).count();
        let fills = scene.commands.iter().filter(|c| matches!(c.step, Step::Fill { .. })).count();
        assert_eq!(paths, 1);
        assert_eq!(fills, 0);
        assert_eq!(scene.wake, None);
    }

    #[test]
    fn testMarkersSparksSimulationClampsAtStartupAndClearsWhenDisabled() {
        let mut timer = base_timer();
        timer.markers = true;
        let mut motion = Motion::default();
        let frame = Frame { width: 40., height: 40., ..Frame::default() };

        let mut scene = super::super::Scene::default();
        {
            let mut pen = scene.pen(0, 0);
            timer.draw(&mut motion, 0, InstanceId(1), true, frame, 1.0, 100.0, Grid::default(), [1., 1., 1., 1.], &mut pen);
        }
        assert_eq!(motion.startup_spark_time, Some(1.0));
        assert_eq!(motion.overlay.as_ref().map(|o| o.particles.len()), Some(1));

        let first_particles = motion.overlay.as_ref().unwrap().particles.clone();
        let mut scene2 = super::super::Scene::default();
        {
            let mut pen = scene2.pen(0, 0);
            timer.draw(&mut motion, 0, InstanceId(1), true, frame, 1.05, 100.05, Grid::default(), [1., 1., 1., 1.], &mut pen);
        }
        assert_eq!(motion.startup_spark_time, Some(1.0));
        assert_eq!(motion.overlay.as_ref().unwrap().particles, first_particles);

        let mut scene3 = super::super::Scene::default();
        {
            let mut pen = scene3.pen(0, 0);
            timer.draw(&mut motion, 0, InstanceId(1), true, frame, 5.0, 105.0, Grid::default(), [1., 1., 1., 1.], &mut pen);
        }
        assert_eq!(motion.startup_spark_time, None);
        assert!(motion.overlay.as_ref().unwrap().particles.len() > 1);
        assert!(scene3.wake.is_some_and(|w| w <= FRAME + 1e-9));

        let mut scene4 = super::super::Scene::default();
        {
            let mut pen = scene4.pen(0, 0);
            timer.draw(&mut motion, 0, InstanceId(1), false, frame, 5.1, 105.1, Grid::default(), [1., 1., 1., 1.], &mut pen);
        }
        assert!(motion.overlay.is_none());
        assert_eq!(motion.startup_spark_time, None);
        assert!(scene4.commands.iter().any(|c| matches!(c.step, Step::Fill { .. })));
    }

    #[test]
    fn testOnChangeEmitsHalfAndTimeoutOnceAndSchedulesDue() {
        let mut timer = base_timer();
        timer.has_change = true;
        timer.paused = true;
        let mut motion = Motion::default();
        let frame = Frame { width: 40., height: 40., ..Frame::default() };

        let mut scene = super::super::Scene::default();
        {
            let mut pen = scene.pen(0, 3);
            timer.draw(&mut motion, 3, InstanceId(9), true, frame, 0., 102.0, Grid::default(), [1., 1., 1., 1.], &mut pen);
        }
        assert!(scene.timer_events.is_empty());
        assert!(scene.wake.is_some_and(|w| (w - 3.0).abs() < 1e-9));

        timer.paused = false;
        let mut scene2 = super::super::Scene::default();
        {
            let mut pen = scene2.pen(0, 3);
            timer.draw(&mut motion, 3, InstanceId(9), true, frame, 3., 105.0, Grid::default(), [1., 1., 1., 1.], &mut pen);
        }
        assert_eq!(scene2.timer_events, vec![TimerEvent { instance: 3, id: InstanceId(9), event: "half" }]);

        let mut scene3 = super::super::Scene::default();
        {
            let mut pen = scene3.pen(0, 3);
            timer.draw(&mut motion, 3, InstanceId(9), true, frame, 4., 106.0, Grid::default(), [1., 1., 1., 1.], &mut pen);
        }
        assert!(scene3.timer_events.is_empty());

        let mut scene4 = super::super::Scene::default();
        {
            let mut pen = scene4.pen(0, 3);
            timer.draw(&mut motion, 3, InstanceId(9), true, frame, 8., 113.0, Grid::default(), [1., 1., 1., 1.], &mut pen);
        }
        assert_eq!(scene4.timer_events, vec![TimerEvent { instance: 3, id: InstanceId(9), event: "timeout" }]);

        let mut scene5 = super::super::Scene::default();
        {
            let mut pen = scene5.pen(0, 3);
            timer.draw(&mut motion, 3, InstanceId(9), true, frame, 9., 114.0, Grid::default(), [1., 1., 1., 1.], &mut pen);
        }
        assert!(scene5.timer_events.is_empty());
    }
}
