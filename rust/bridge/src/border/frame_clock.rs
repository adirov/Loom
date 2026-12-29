use super::{Number, guard, lend_written};
use loom_animation_clock::{
    self as clock, Curve, FramePacer, Kind, Preset, RatePreference, Timing,
};
use loom_motion::{
    Rect,
    modal::{self, Channel, ModalMotion, Spring},
};

impl Number for FramePacer {}

#[repr(C)]
#[derive(Default)]
struct RateChoice {
    minimum: f32,
    maximum: f32,
    preferred: f32,
    valid: bool,
}

#[repr(C)]
#[derive(Default)]
struct SpringResponse {
    duration: f64,
    delay: f64,
    stiffness: f64,
    damping: f64,
}

#[repr(C)]
#[derive(Default)]
struct Sample {
    rect: Rect,
    fraction: f64,
}

#[repr(C)]
#[derive(Default)]
struct Playback {
    duration: f64,
    count: usize,
}

control_calls! {
    fn loom_pacer_new() -> FramePacer = FramePacer::default(), FramePacer::default();
    fn loom_pacer_resume(state:*mut FramePacer, now:f64) -> () = (), {
        lend_written(state, 1, |states| {
            if let Some([pacer]) = states { pacer.resume(now) }
        });
    };
    fn loom_pacer_step(state:*mut FramePacer, timestamp:f64, period:f64, end:f64, work:f64, native_period:f64) -> bool = false,
        lend_written(state, 1, |states| {
            let Some([pacer]) = states else { return false };
            pacer.frame(timestamp, period, end, work, native_period)
        });
    fn loom_pacer_fitting(state:FramePacer, demand:f64, native_period:f64) -> i64 = state.divisor,
        state.fitting(demand, native_period);
    fn loom_clock_rate(fast:bool, paced:bool, rate:f32, limit:f32, screen:f32, low_power:bool) -> RateChoice = RateChoice::default(), {
        let Some(choice) = RatePreference::resolve(fast, paced.then_some(rate), limit, screen, low_power) else {
            return RateChoice::default();
        };
        RateChoice { minimum: choice.minimum, maximum: choice.maximum, preferred: choice.preferred, valid: true }
    };
    fn loom_clock_clamp_period(delta:f64) -> f64 = 0., clock::clamped_frame_period(delta);
    fn loom_clock_requested_fps(rate:f64, untrusted:bool) -> f64 = 0., clock::clamped_requested_fps(rate, untrusted);
    fn loom_clock_bench_rate(requested:i64) -> i64 = 1, clock::clamped_bench_rate(requested);
    fn loom_clock_top_rate(cap:f32, screen:f32) -> f32 = 0., clock::top_rate(cap, screen);
    fn loom_clock_fixed_divisor(top:f64, rate:f64) -> i64 = 1, clock::RateMode::Fixed(rate).divisor(top).unwrap_or(1);
    fn loom_clock_divisor(screen:f32, paced:f32, fixed:bool, divisor:i64, capped:bool, pacer:i64) -> i64 = 1,
        clock::divisor(screen, paced, fixed.then_some(divisor), capped, pacer);
    fn loom_clock_paced_rate(divisor:i64, top:f32, requested:f32) -> f32 = f32::NAN,
        clock::paced_rate(divisor, top, requested).unwrap_or(f32::NAN);
    fn loom_clock_should_pace(automatic:bool, screen:f32, paced:f32, requested:f32, top:f32) -> bool = false,
        clock::should_pace(automatic, screen, paced, requested, top);
    fn loom_clock_timer_rate(fast:bool, screen:f32, limit:f32, paced:bool, rate:f32) -> f64 = 0.,
        clock::desired_timer_rate(fast, screen, limit, paced.then_some(rate));
}

control_calls! {
    fn loom_clock_spring(response:f64, bounce:f64, delay:f64) -> SpringResponse = SpringResponse::default(), {
        let timing = Timing::spring(response, bounce, delay);
        let Kind::Spring { stiffness, damping, .. } = timing.kind else { return SpringResponse::default() };
        SpringResponse { duration: timing.duration, delay: timing.delay, stiffness, damping }
    };
    fn loom_clock_settling(mass:f64, stiffness:f64, damping:f64) -> f64 = 0., Timing::settling(mass, stiffness, damping);
    fn loom_clock_settling_duration(mass:f64, stiffness:f64, damping:f64) -> f64 = 0.,
        Timing::settling_duration(mass, stiffness, damping);
    fn loom_clock_bezier(a:f64, b:f64, c:f64, d:f64, progress:f64) -> f64 = 0., clock::bezier(a, b, c, d, progress);
    fn loom_clock_snap(a:f64, b:f64, c:f64, d:f64, progress:f64) -> f64 = 0., clock::snapping_bezier(a, b, c, d, progress);
    fn loom_clock_remaining(omega:f64, damping:f64, velocity:f64, time:f64) -> f64 = 0.,
        clock::remaining(omega, damping, velocity, time);
    fn loom_clock_residual(mass:f64, stiffness:f64, damping:f64, velocity:f64, time:f64) -> f64 = 0.,
        clock::residual_spring(mass, stiffness, damping, velocity, time);
    fn loom_clock_spring_progress(mass:f64, stiffness:f64, damping:f64, span:f64, duration:f64, time:f64) -> f64 = 0.,
        Timing::new(Kind::Spring { mass, stiffness, damping, spring_duration: span }, duration, 0.).progress(time);
    fn loom_clock_phase(curve:u8, elapsed:f64, duration:f64, repeats:bool) -> f64 = 0., {
        let curve = match curve {
            1 => Curve::EaseOut,
            2 => Curve::EaseInOut,
            _ => Curve::Linear,
        };
        curve.phase(elapsed, duration, repeats)
    };
    fn loom_clock_preset(preset:u8, duration:f64, time:f64) -> f64 = 0., {
        let kind = match preset {
            0 => Preset::Linear,
            1 => Preset::EaseIn,
            2 => Preset::EaseOut,
            3 => Preset::EaseInOut,
            _ => Preset::Default,
        };
        Timing::new(Kind::Timing(kind), duration, 0.).progress(time)
    };
}

control_calls! {
    fn loom_modal_motion(control:Rect, modal:Rect, opening:bool, start:Rect, position:Spring, width:Spring, height:Spring) -> ModalMotion = ModalMotion::default(),
        ModalMotion::new(control, modal, opening, Some(start), [position, width, height]);
    fn loom_modal_can_retarget(motion:ModalMotion, modal:Rect) -> bool = false, motion.can_retarget(modal);
    fn loom_modal_retarget(motion:ModalMotion, modal:Rect, elapsed:f64, position:Spring, width:Spring, height:Spring) -> ModalMotion = motion,
        motion.retargeted(modal, elapsed, [position, width, height]);
    fn loom_modal_sample(motion:ModalMotion, fraction:f64) -> Sample = Sample::default(), {
        let (rect, fraction) = motion.sample(fraction);
        Sample { rect, fraction }
    };
    fn loom_modal_playback(motion:ModalMotion, scale:f64) -> Playback = Playback::default(), {
        let (duration, count) = motion.playback(scale);
        Playback { duration, count }
    };
    fn loom_modal_size_fraction(motion:ModalMotion, width:f64, height:f64) -> f64 = 0., motion.size_fraction(width, height);
    fn loom_modal_value(channel:Channel, time:f64) -> f64 = 0., channel.value(time);
    fn loom_modal_velocity(channel:Channel, time:f64) -> f64 = 0., channel.velocity(time);
    fn loom_modal_settling(channel:Channel) -> f64 = 0., channel.settling_time();
    fn loom_modal_elapsed(now:f64, begin:f64, scale:f64) -> f64 = 0., modal::elapsed(now, begin, scale);
    fn loom_modal_smoothstep(start:f64, end:f64, value:f64) -> f64 = 0., modal::smoothstep(start, end, value);
}
