use loom_animation_clock::{
    Change, Completion, Easing, FrameClockRegistry, FramePacer, Frames, Keyframe, Kind, LayerId, LayerState, Output, Preset, Property,
    Segment, StrokeKeyframes, Timeline, Timing,
};
use std::sync::Arc;

fn linear(duration: f64) -> Timing {
    Timing::new(Kind::Timing(Preset::Linear), duration, 0.0)
}

fn move_to(layer: LayerId, destination: f64, timing: Timing, token: u64) -> Change {
    Change {
        layer,
        property: Property::PositionX,
        destination,
        timing: Some(timing),
        frames: None,
        token: Some(token),
    }
}

#[test]
fn spring_response_and_bounce_stay_inside_their_limits() {
    let slow = Timing::spring(1e9, 0.0, 0.0);
    let capped = Timing::spring(Timing::MAXIMUM_RESPONSE, 0.0, 0.0);
    assert_eq!(slow.kind, capped.kind);
    assert_eq!(Timing::spring(1.0, 5.0, -3.0).delay, 0.0);
    assert!(!Timing::spring(f64::NAN, 0.0, 0.0).is_playable());
}

#[test]
fn timings_that_cannot_play_are_refused() {
    assert!(linear(1.0).is_playable());
    assert!(!Timing::new(Kind::Timing(Preset::Linear), 1.0, -0.5).is_playable());
    assert!(!Timing::new(Kind::Bezier(1.5, 0.0, 0.5, 1.0), 1.0, 0.0).is_playable());
    let spring = Kind::Spring { mass: 0.0, stiffness: 1.0, damping: 1.0, spring_duration: 0.0 };
    assert!(!Timing::new(spring, 1.0, 0.0).is_playable());
    assert_eq!(linear(2.0).progress(1.0), 0.5);
    assert_eq!(linear(2.0).progress(3.0), 1.0);
}

#[test]
fn stroke_keyframes_need_both_ends_and_rising_times() {
    let segments = vec![Segment::Hold, Segment::Eased(Easing::EASE_OUT)];
    let values = vec![1.0, 2.0, 3.0];
    assert!(StrokeKeyframes::new(vec![0.0, 0.5, 1.0], values.clone(), segments.clone()).is_some());
    assert!(StrokeKeyframes::new(vec![0.0, 0.5, 0.5], values.clone(), segments.clone()).is_none());
    assert!(StrokeKeyframes::new(vec![0.1, 0.5, 1.0], values.clone(), segments.clone()).is_none());
    assert!(StrokeKeyframes::new(vec![0.0, 1.0], vec![1.0, f64::NAN], vec![Segment::Linear]).is_none());
    assert!(Easing::new(1.5, 0.0, 0.5, 1.0).is_none());
    let keys = StrokeKeyframes::new(vec![0.0, 0.5, 1.0], values, segments).unwrap();
    assert_eq!(keys.value(0.25), Some(1.0));
    assert_eq!(keys.value(0.5), Some(2.0));
    assert_eq!(keys.value(f64::NAN), None);
}

#[test]
fn a_pacer_halves_under_load_and_returns_when_calm() {
    let (period, mut now, mut pacer) = (1.0 / 120.0, 1.0, FramePacer::default());
    for _ in 0..40 {
        now += period;
        pacer.frame(now, period, now + period, period * 0.3, period);
    }
    assert_eq!(pacer.divisor, 1);
    for _ in 0..40 {
        now += period * 2.0;
        pacer.frame(now, period, now + period, period * 1.5, period);
    }
    assert!(pacer.divisor > 1);
    for _ in 0..2000 {
        let paced = period * pacer.divisor as f64;
        now += paced;
        pacer.frame(now, paced, now + paced, period * 0.1, period);
    }
    assert_eq!(pacer.divisor, 1);
}

#[test]
fn a_timeline_finishes_replaces_and_cancels() {
    let mut timeline = Timeline::new();
    let layer = timeline.make_layer(LayerState::default());
    let mut out = Output::default();
    timeline.commit(0.0, &[move_to(layer, 100.0, linear(1.0), 1)], &mut out);
    assert!(timeline.has_animations());
    out.clear();
    timeline.advance(0.5, &mut out);
    assert_eq!(out.updates.len(), 1);
    assert!((timeline.presentation(layer, Property::PositionX).unwrap() - 50.0).abs() < 1e-9);
    out.clear();
    timeline.commit(0.5, &[move_to(layer, 0.0, linear(1.0), 2)], &mut out);
    assert_eq!(out.completions, [Completion { token: 1, finished: false }]);
    out.clear();
    timeline.advance(2.0, &mut out);
    assert_eq!(out.completions, [Completion { token: 2, finished: true }]);
    assert!(!timeline.has_animations());
    assert_eq!(timeline.presentation(layer, Property::PositionX), Some(0.0));
    out.clear();
    timeline.advance(3.0, &mut out);
    assert!(out.updates.is_empty() && out.completions.is_empty());
}

#[test]
fn a_timeline_refuses_what_cannot_play() {
    let mut timeline = Timeline::new();
    let layer = timeline.make_layer(LayerState { position_x: f64::NAN, ..LayerState::default() });
    assert_eq!(timeline.presentation(layer, Property::PositionX), Some(0.0));
    let mut out = Output::default();
    timeline.commit(f64::NAN, &[move_to(layer, 1.0, linear(1.0), 7)], &mut out);
    assert_eq!(out.completions, [Completion { token: 7, finished: false }]);
    out.clear();
    let keyframes = vec![Keyframe { time: 0.6, value: 1.0 }, Keyframe { time: 0.4, value: 2.0 }];
    let change = Change { frames: Some(Arc::new(Frames { keyframes, segments: None })), ..move_to(layer, 1.0, linear(1.0), 8) };
    timeline.commit(0.0, &[change], &mut out);
    assert_eq!(out.completions, [Completion { token: 8, finished: false }]);
    assert!(!timeline.has_animations());
    timeline.remove(layer, &mut out);
    assert!(!timeline.is_attached(layer));
}

#[test]
fn a_subscriber_removed_during_a_delivery_still_gets_its_turn() {
    let mut registry = FrameClockRegistry::new();
    let (first, second) = (registry.add(0.0, false, None), registry.add(0.0, false, None));
    let ids = registry.begin_delivery();
    registry.remove(second);
    assert_eq!(registry.count(), 1);
    let ticked: Vec<usize> = ids.into_iter().filter(|&id| registry.notify(id, 5.0).is_some()).collect();
    registry.end_delivery();
    assert_eq!(ticked, [first, second]);
    assert!(registry.notify(second, 6.0).is_none());
}

fn short_keyframe_move(layer: LayerId, token: u64) -> Change {
    let keyframes = vec![Keyframe { time: 0.5, value: 3.0 }];
    let segments = Some(vec![Segment::Linear, Segment::Hold]);
    Change { frames: Some(Arc::new(Frames { keyframes, segments })), ..move_to(layer, 10.0, linear(0.01), token) }
}

#[test]
fn a_long_animation_does_not_make_the_lists_of_short_ones_grow() {
    let mut timeline = Timeline::new();
    let (long, short) = (timeline.make_layer(LayerState::default()), timeline.make_layer(LayerState::default()));
    let mut out = Output::default();
    timeline.commit(0.0, &[move_to(long, 1.0, linear(1e9), 0)], &mut out);
    let mut now = 0.0;
    let mut held = Vec::new();
    for round in 0..6000 {
        now += 0.02;
        out.clear();
        timeline.commit(now, &[short_keyframe_move(short, round)], &mut out);
        now += 0.02;
        timeline.advance(now, &mut out);
        if round == 1000 || round == 5999 {
            held.push(timeline.footprint());
        }
    }
    assert_eq!(timeline.running(), 1);
    assert_eq!(held[0], held[1]);
    assert!(held[1] < 4096);
}

#[test]
fn removed_layers_give_their_place_back_and_old_ids_stay_dead() {
    let mut timeline = Timeline::new();
    let mut out = Output::default();
    let first = timeline.make_layer(LayerState::default());
    timeline.remove(first, &mut out);
    for _ in 0..10_000 {
        let layer = timeline.make_layer(LayerState::default());
        timeline.remove(layer, &mut out);
    }
    let reused = timeline.make_layer(LayerState { position_x: 5.0, ..LayerState::default() });
    assert!(timeline.footprint() < 4096);
    assert!(!timeline.is_attached(first));
    assert_eq!(timeline.presentation(first, Property::PositionX), None);
    timeline.commit(0.0, &[move_to(first, 9.0, linear(1.0), 3)], &mut out);
    assert_eq!(out.completions, [Completion { token: 3, finished: false }]);
    assert_eq!(timeline.presentation(reused, Property::PositionX), Some(5.0));
    assert!(!timeline.has_animations());
}

#[test]
fn a_big_input_runs_on_a_small_stack() {
    let run = std::thread::Builder::new().stack_size(512 * 1024).spawn(|| {
        let mut timeline = Timeline::new();
        let layers: Vec<LayerId> = (0..20_000).map(|_| timeline.make_layer(LayerState::default())).collect();
        let changes: Vec<Change> = layers.iter().map(|&layer| short_keyframe_move(layer, 0)).collect();
        let mut out = Output::default();
        timeline.commit(0.0, &changes, &mut out);
        timeline.advance(1.0, &mut out);
        timeline.running()
    });
    assert_eq!(run.unwrap().join().unwrap(), 0);
}

#[test]
fn animations_sharing_a_timing_and_a_start_show_what_each_would_alone() {
    let spring = Timing::spring(0.8, 0.3, 0.05);
    let curve = Timing::new(Kind::Bezier(0.2, 0.9, 0.3, 1.2), 1.5, 0.0);
    let timings = [spring, spring, spring, curve, curve, linear(2.0), curve, spring];
    let mut timeline = Timeline::new();
    let mut out = Output::default();
    let layers: Vec<LayerId> = timings.iter().map(|_| timeline.make_layer(LayerState::default())).collect();
    let starts = [0.0, 0.0, 0.1, 0.1, 0.1, 0.1, 0.0, 0.1];
    for start in [0.0, 0.1] {
        let changes: Vec<Change> = (0..timings.len()).filter(|&at| starts[at] == start).map(|at| move_to(layers[at], 1.0, timings[at], 0)).collect();
        timeline.commit(start, &changes, &mut out);
    }
    for step in 1..60 {
        let now = 0.1 + step as f64 * 0.05;
        timeline.advance(now, &mut out);
        for (at, layer) in layers.iter().enumerate() {
            let shown = timeline.presentation(*layer, Property::PositionX).unwrap();
            assert_eq!(shown.to_bits(), timings[at].progress(now - starts[at]).to_bits());
        }
    }
}

#[test]
fn invalid_single_replacement_advances_the_original_and_preserves_completion_order() {
    let mut timeline = Timeline::new();
    let layer = timeline.make_layer(LayerState::default());
    let mut out = Output::default();
    timeline.commit(0.0, &[move_to(layer, 10.0, linear(1.0), 1)], &mut out);
    assert!(out.updates.is_empty());
    assert_eq!(out.models.len(), 1);
    let held = timeline.footprint();
    out.clear();
    timeline.commit(0.5, &[move_to(layer, f64::NAN, linear(1.0), 2)], &mut out);
    assert_eq!(timeline.presentation(layer, Property::PositionX), Some(5.0));
    assert_eq!(timeline.model(layer, Property::PositionX), Some(10.0));
    assert!(out.models.is_empty());
    assert_eq!(out.completions, [Completion { token: 2, finished: false }]);
    out.clear();
    timeline.commit(1.0, &[move_to(layer, 3.0, linear(f64::INFINITY), 3)], &mut out);
    assert_eq!(out.completions, [Completion { token: 1, finished: true }, Completion { token: 3, finished: false }]);
    assert_eq!(timeline.footprint(), held);
    assert!(!timeline.has_animations());
}

#[test]
fn registry_finds_live_ids_across_gaps() {
    let mut registry = FrameClockRegistry::new();
    let ids: Vec<_> = (0..6).map(|i| registry.add(0.0, i == 4, None)).collect();
    registry.remove(ids[0]);
    registry.remove(ids[2]);
    assert_eq!(registry.begin_delivery(), [ids[1], ids[3], ids[4], ids[5]]);
    assert!(registry.notify(ids[0], 1.0).is_none());
    assert!(registry.notify(ids[2], 1.0).is_none());
    assert!(registry.notify(ids[4], 1.0).unwrap().fast);
    assert!(!registry.notify(ids[5], 1.0).unwrap().fast);
    registry.end_delivery();
}

#[test]
fn scalar_easing_matches_bisection_at_and_around_cell_boundaries() {
    use loom_animation_clock::{Curve, ScalarTrack, Values};
    let step = 1.0 / (1 << 24) as f64;
    for (curve, x1) in [(Curve::EaseOut, 0.0), (Curve::EaseInOut, 0.42)] {
        let track = ScalarTrack::new(Values::Tween(0.0, 1.0), 1.0, curve, false);
        for cell in [1, 2, 31, 123456, 1 << 23, (1 << 24) - 1] {
            let t = cell as f64 * step;
            let u = 1.0 - t;
            let x = 3.0 * u * t * (u * x1 + t * 0.58) + t * t * t;
            for phase in [x.next_down(), x, x.next_up()] {
                let mid = if phase <= x { t - step * 0.5 } else { t + step * 0.5 };
                let expected = mid * mid * (3.0 - 2.0 * mid);
                assert_eq!(track.sample(phase).unwrap().to_bits(), expected.to_bits());
            }
        }
    }
}
