use loom_animation_clock::{
    Change, Curve, Frames, Easing, FrameClockRegistry, FramePacer, Key, Keyframe, Kind, LayerId, LayerState, Output, Preset,
    Property, ScalarTrack, Segment, StrokeKeyframes, Timeline, Timing, Values,
};
use std::sync::Arc;
use std::time::Instant;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545F4914F6CDD1D)
    }

    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / 9007199254740992.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn peak_megabytes() -> f64 {
    let text = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    text.lines()
        .find_map(|line| line.strip_prefix("VmHWM:"))
        .and_then(|rest| rest.split_whitespace().next()?.parse::<f64>().ok())
        .map_or(0.0, |kilobytes| kilobytes / 1024.0)
}

fn report(name: &str, mut frames: Vec<f64>, extra: &str) {
    frames.sort_by(f64::total_cmp);
    let count = frames.len();
    let (median, p99, worst) = (frames[count / 2], frames[(count - 1).min(count * 99 / 100)], frames[count - 1]);
    println!(
        "{name} | frames {count} | median {:.6} ms | p99 {:.6} ms | worst {:.6} ms | peak {:.1} MB{extra}",
        median * 1000.0,
        p99 * 1000.0,
        worst * 1000.0,
        peak_megabytes()
    );
}

struct Made {
    layer: LayerId,
    property: Property,
    destination: f64,
    timing: Timing,
    frames: Option<Arc<Frames>>,
}

fn make_change(rng: &mut Rng, layers: &[LayerId], index: usize, keyed: usize, shared: usize, group: &mut Option<Timing>) -> Made {
    let layer = layers[index % layers.len()];
    let property = [Property::PositionX, Property::PositionY, Property::Opacity][(index / layers.len()) % 3];
    let duration = 4.0 + rng.unit() * 8.0;
    let delay = rng.unit() * 0.5;
    let kind = rng.below(10);
    let timing = match kind {
        0..=3 => {
            let preset = Preset::named(["easeInOut", "easeIn", "easeOut", "default", "linear"][kind]);
            Timing::new(Kind::Timing(preset), duration, delay)
        }
        4 | 5 => {
            let (a, b, c, d) = (rng.unit(), rng.unit() * 2.0 - 0.5, rng.unit(), rng.unit() * 2.0 - 0.5);
            Timing::new(Kind::Bezier(a, b, c, d), duration, delay)
        }
        6 | 7 => {
            let (response, bounce) = (1.0 + rng.unit() * 3.0, rng.unit() * 0.6);
            Timing::spring(response, bounce, delay)
        }
        _ => {
            let (stiffness, damping) = (80.0 + rng.unit() * 200.0, 5.0 + rng.unit() * 20.0);
            Timing::new(Kind::Spring { mass: 1.0, stiffness, damping, spring_duration: duration }, duration, delay)
        }
    };
    let timing = match group {
        Some(first) if shared > 0 && !index.is_multiple_of(shared) => *first,
        _ => {
            *group = Some(timing);
            timing
        }
    };
    let mut frames = None;
    if index < keyed {
        let count = 200;
        let keyframes = (1..=count).map(|n| Keyframe { time: n as f64 / (count + 1) as f64, value: rng.unit() * 100.0 }).collect();
        let segments = Some((0..=count).map(|_| [Segment::Linear, Segment::Hold, Segment::Eased(Easing::EASE_IN_OUT)][rng.below(3)]).collect());
        frames = Some(Arc::new(Frames { keyframes, segments }));
    }
    let destination = if property == Property::Opacity { rng.unit() } else { rng.unit() * 500.0 };
    Made { layer, property, destination, timing, frames }
}

fn commit(timeline: &mut Timeline, time: f64, made: &[Made], out: &mut Output) {
    let changes: Vec<Change> = made
        .iter()
        .map(|m| Change { layer: m.layer, property: m.property, destination: m.destination, timing: Some(m.timing), frames: m.frames.clone(), token: Some(0) })
        .collect();
    timeline.commit(time, &changes, out);
}

fn scene(name: &str, animations: usize, keyed: usize, fps: f64, late: bool, churn: usize, shared: usize) {
    let mut rng = Rng(0x9E3779B97F4A7C15);
    let mut timeline = Timeline::new();
    let layers: Vec<LayerId> = (0..(animations / 3).max(1)).map(|_| timeline.make_layer(LayerState::default())).collect();
    let (mut updates, mut completions) = (0, 0);
    let mut out = Output::default();
    let mut group = None;
    let first: Vec<Made> = (0..animations).map(|index| make_change(&mut rng, &layers, index, keyed, shared, &mut group)).collect();
    commit(&mut timeline, 0.0, &first, &mut out);
    updates += out.updates.len();
    completions += out.completions.len();
    let (mut now, mut costs) = (0.0, Vec::new());
    for frame in 0..(14.0 * fps) as usize {
        let mut step = 1.0 / fps;
        if late {
            match rng.below(100) {
                0..=4 => step *= 3.0,
                5 => step *= 12.0,
                _ => {}
            }
        }
        now += step;
        let started = Instant::now();
        out.clear();
        if churn > 0 && frame % 4 == 0 {
            let made: Vec<Made> = (0..churn)
                .map(|_| {
                    let index = rng.below(animations);
                    make_change(&mut rng, &layers, index, keyed, 0, &mut None)
                })
                .collect();
            commit(&mut timeline, now, &made, &mut out);
        } else {
            timeline.advance(now, &mut out);
        }
        costs.push(started.elapsed().as_secs_f64());
        updates += out.updates.len();
        completions += out.completions.len();
    }
    report(name, costs, &format!(" | updates {updates} completions {completions} running {}", timeline.has_animations()));
}

fn timed(body: impl FnOnce() -> f64) -> (f64, f64) {
    let started = Instant::now();
    let sum = body();
    (started.elapsed().as_secs_f64(), sum)
}

fn idle_add() {
    let mut clocks: Vec<_> = (0..64).map(|_| {
        let mut timeline = Timeline::new();
        let layer = timeline.make_layer(LayerState::default());
        (timeline, layer, Output::default())
    }).collect();
    let timing = Some(Timing::new(Kind::Timing(Preset::Linear), 1.0, 0.0));
    let mut samples = Vec::with_capacity(4096);
    for step in 0..4096 {
        let now = step as f64;
        let destination = if step % 2 == 0 { 0.25 } else { 0.75 };
        let started = Instant::now();
        for (timeline, layer, out) in &mut clocks {
            let change = Change { layer: *layer, property: Property::Opacity, destination, timing, frames: None, token: None };
            timeline.commit(now, &[change], out);
        }
        samples.push(started.elapsed().as_secs_f64() * 1e9 / clocks.len() as f64);
        for (timeline, layer, out) in &mut clocks {
            assert!(timeline.has_animations());
            timeline.advance(now + 1.0, out);
            assert!(!timeline.has_animations());
            assert_eq!(timeline.presentation(*layer, Property::Opacity), Some(destination));
            out.clear();
        }
    }
    samples.sort_by(f64::total_cmp);
    println!("add one animation while idle | {:.1} ns each", samples[samples.len() / 2]);
}

fn main() {
    idle_add();
    scene("timeline 6000 anims 60fps", 6000, 0, 60.0, false, 0, 0);
    scene("timeline 6000 anims 120fps", 6000, 0, 120.0, false, 0, 0);
    scene("timeline 6000 anims 120fps late frames", 6000, 0, 120.0, true, 0, 0);
    scene("timeline 3000 anims, 300 with 200 keyframes, 120fps late", 3000, 300, 120.0, true, 0, 0);
    scene("timeline 6000 anims, in groups of 100 sharing a timing, 120fps", 6000, 0, 120.0, false, 0, 100);
    scene("timeline 6000 anims, 400 replaced every 4th frame, 120fps", 6000, 0, 120.0, false, 400, 0);
    {
        let mut rng = Rng(77);
        let (mut pacer, mut costs, mut time, mut flips) = (FramePacer::default(), Vec::new(), 1.0, 0);
        for _ in 0..200_000 {
            let period = 1.0 / 120.0;
            let work = period * (0.2 + rng.unit() * 1.2);
            time += period * if rng.below(50) == 0 { 3.0 } else { 1.0 };
            let started = Instant::now();
            if pacer.frame(time, period, time + work, work, period) {
                flips += 1;
            }
            costs.push(started.elapsed().as_secs_f64());
        }
        report("pacer 200000 frames", costs, &format!(" | transitions {flips}"));
    }
    {
        let mut rng = Rng(78);
        let mut registry = FrameClockRegistry::new();
        for _ in 0..1000 {
            let (fps, fast) = (30.0 + rng.unit() * 90.0, rng.below(10) == 0);
            registry.add(fps, fast, None);
        }
        let (mut costs, mut now, mut ticks) = (Vec::new(), 10.0, 0);
        for _ in 0..20_000 {
            now += 1.0 / 120.0;
            let started = Instant::now();
            let _ = registry.next_tick(now);
            for id in registry.begin_delivery() {
                if registry.notify(id, now).is_some() {
                    ticks += 1;
                }
            }
            registry.end_delivery();
            costs.push(started.elapsed().as_secs_f64());
        }
        report("registry 1000 subscribers 20000 deliveries", costs, &format!(" | ticks {ticks}"));
    }
    let mut rng = Rng(79);
    let keys: Vec<Key> = (0..=1000).map(|n| Key { at: n as f64 / 1000.0, value: rng.unit() }).collect();
    let track = ScalarTrack::new(Values::Keyframes(keys), 2.0, Curve::EaseInOut, true);
    let (spent, sum) = timed(|| (0..2_000_000).map(|i| track.sample(i as f64 * 0.00137).unwrap_or(0.0)).sum());
    println!("scalar track 2000000 samples (1001 keys) | {:.1} ns each | sum {sum:.3}", spent / 2e6 * 1e9);
    let times: Vec<f64> = (0..=1000).map(|n| n as f64 / 1000.0).collect();
    let values: Vec<f64> = times.iter().map(|_| rng.unit()).collect();
    let stroke = StrokeKeyframes::new(times, values, vec![Segment::Eased(Easing::EASE_IN_OUT); 1000]).unwrap();
    let (spent, sum) = timed(|| (0..2_000_000).map(|i| stroke.value((i % 100_000) as f64 / 100_000.0).unwrap_or(0.0)).sum());
    println!("stroke keyframes 2000000 samples (1001 keys eased) | {:.1} ns each | sum {sum:.3}", spent / 2e6 * 1e9);
    let spring = Timing::new(Kind::Spring { mass: 1.0, stiffness: 200.0, damping: 12.0, spring_duration: 0.0 }, 2.0, 0.0);
    let (spent, sum) = timed(|| (0..2_000_000).map(|i| spring.progress((i % 4000) as f64 / 2000.0)).sum());
    println!("spring progress 2000000 calls | {:.1} ns each | sum {sum:.3}", spent / 2e6 * 1e9);
    let curve = Timing::new(Kind::Bezier(0.2, 0.9, 0.3, 1.2), 2.0, 0.0);
    let (spent, sum) = timed(|| (0..2_000_000).map(|i| curve.progress((i % 4000) as f64 / 2000.0)).sum());
    println!("bezier progress 2000000 calls | {:.1} ns each | sum {sum:.3}", spent / 2e6 * 1e9);
}
