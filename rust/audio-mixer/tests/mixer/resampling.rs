use crate::{Scene, level, peak, tone};
use loom_audio_mixer::resampler::{FASTEST, Pace, REACH, WHOLE};
use loom_audio_mixer::{Clip, Kind};
use std::f64::consts::{PI, SQRT_2};
use std::sync::Arc;

fn play(clip: &Arc<Clip>, loops: bool, frames: usize, pitch: impl Fn(usize) -> f32) -> Vec<f32> {
    let mut scene = Scene::new();
    let player = scene.player(Kind::Spatial);
    scene.control.set_rate(player, pitch(0));
    scene.start(player, clip, loops);
    let mut heard = Vec::new();
    while heard.len() < frames {
        scene.control.set_rate(player, pitch(heard.len()));
        heard.extend(
            scene
                .render(480)
                .iter()
                .map(|frame| frame[0] * SQRT_2 as f32),
        );
    }
    heard
}

fn decibels(level: f64) -> f64 {
    20.0 * (level / 0.5 + 1e-9).log10()
}

fn split(sound: &[f32], hertz: f64) -> (f64, f64) {
    let turn = 2.0 * PI * hertz / 48_000.0;
    let part = &sound[2_400..12_000];
    let waves = || (0..part.len()).map(|index| (turn * index as f64).sin_cos());
    let (mut a, mut b, mut both, mut x, mut y) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for ((sine, cosine), sample) in waves().zip(part) {
        a += sine * sine;
        b += cosine * cosine;
        both += sine * cosine;
        x += f64::from(*sample) * sine;
        y += f64::from(*sample) * cosine;
    }
    let whole = a * b - both * both;
    let (first, second) = ((x * b - y * both) / whole, (y * a - x * both) / whole);
    let rest: f64 = waves()
        .zip(part)
        .map(|((sine, cosine), sample)| f64::from(*sample) - first * sine - second * cosine)
        .map(|gap| gap * gap)
        .sum();
    let rest = (rest * 2.0 / part.len() as f64).sqrt();
    (decibels(first.hypot(second)), decibels(rest))
}

#[test]
fn tones_keep_their_level_and_shape_at_every_rate() {
    let tones = [
        (8_000, 1_000.0),
        (8_000, 2_700.0),
        (11_025, 3_700.0),
        (22_050, 7_500.0),
        (44_100, 1_000.0),
        (44_100, 15_000.0),
        (96_000, 5_000.0),
        (96_000, 15_000.0),
    ];
    for (rate, hertz) in tones {
        let clip = tone(hertz, rate, rate as usize / 2);
        let (level, wrong) = split(&play(&clip, false, 12_000, |_| 1.0), hertz);
        assert!(level.abs() < 0.05, "{hertz} Hz at {rate}: {level}");
        assert!(wrong < -80.0, "{hertz} Hz at {rate}: {wrong}");
    }
}

#[test]
fn a_pitched_tone_keeps_its_level_and_shape() {
    let tones = [
        (1_000.0, 0.25),
        (15_000.0, 0.9),
        (10_000.0, 1.5),
        (7_500.0, 2.0),
        (3_500.0, 4.0),
    ];
    for (hertz, pitch) in tones {
        let sound = play(&tone(hertz, 48_000, 60_000), false, 12_000, |_| pitch);
        let (level, wrong) = split(&sound, hertz * f64::from(pitch));
        assert!(level.abs() < 0.1, "{hertz} Hz, pitch {pitch}: {level}");
        assert!(wrong < -75.0, "{hertz} Hz, pitch {pitch}: {wrong}");
    }
}

#[test]
fn nothing_that_folds_below_twenty_kilohertz_is_heard() {
    let clips = [
        (96_000, 1.0),
        (48_000, 1.3),
        (48_000, 2.0),
        (48_000, 4.0),
        (192_000, 4.0),
    ];
    for (rate, pitch) in clips {
        for landing in [28_000.0, 31_000.0, 47_000.0, 76_500.0] {
            let hertz = landing / f64::from(pitch);
            if hertz < f64::from(rate) / 2.0 {
                let frames = 6_500.0 * f64::from(rate) / 48_000.0 * f64::from(pitch);
                let clip = tone(hertz, rate, frames as usize);
                let peak = peak(&play(&clip, false, 6_000, |_| pitch)[2_400..6_000]);
                let loud = decibels(f64::from(peak));
                assert!(
                    loud < -80.0,
                    "{landing} Hz from {rate}, pitch {pitch}: {loud}"
                );
            }
        }
    }
}

#[test]
fn a_rising_pitch_leaves_out_what_would_fold_from_its_first_frame() {
    let clip = tone(16_000.0, 48_000, 48_000);
    let sound = play(
        &clip,
        false,
        4_800,
        |frame| if frame < 480 { 1.0 } else { 2.0 },
    );
    assert!(decibels(f64::from(peak(&sound[480..]))) < -80.0);
    let clip = tone(9_000.0, 48_000, 48_000);
    let sound = play(&clip, false, 4_800, |frame| {
        [2.5, 1.0, 3.5][(frame / 480).min(2)]
    });
    assert!(decibels(f64::from(peak(&sound[960..]))) < -80.0);
}

#[test]
fn a_moving_pitch_follows_the_tone_without_clicks() {
    for (hertz, slow, fast) in [(300.0, 0.25, 4.0), (3_000.0, 0.5, 2.5), (9_000.0, 0.8, 1.6)] {
        let pitch = |frame: usize| {
            (slow + (fast - slow) * (0.5 - 0.5 * (frame as f64 / 4_000.0).cos())) as f32
        };
        let sound = play(&tone(hertz, 48_000, 96_000), false, 24_000, pitch);
        let (mut place, mut largest) = (0.0, 0.0f64);
        for (index, sample) in sound.iter().enumerate() {
            let wanted = 0.5 * (2.0 * PI * hertz * place / 48_000.0).sin();
            if index > 100 {
                largest = largest.max((f64::from(*sample) - wanted).abs());
            }
            place += f64::from(pitch(index / 480 * 480));
        }
        assert!(decibels(largest) < -70.0, "{hertz} Hz: {largest}");
    }
}

#[test]
fn loops_of_every_length_have_no_seam() {
    let loops = [
        (5, 1.0),
        (7, 2.0),
        (64, 5.0),
        (441, 10.0),
        (1_151, 100.0),
        (5_000, 700.0),
    ];
    for (frames, turns) in loops {
        for (rate, pitch) in [(44_100, 1.0), (22_050, 1.0), (96_000, 1.0), (48_000, 1.7)] {
            let hertz = turns / frames as f64 * f64::from(rate);
            let out = hertz * f64::from(pitch);
            if out < 15_000.0 && hertz < 0.33 * f64::from(rate) {
                let sound = play(&tone(hertz, rate, frames), true, 12_000, |_| pitch);
                let (level, wrong) = split(&sound, out);
                assert!(
                    level.abs() < 0.1,
                    "{frames} at {rate}, pitch {pitch}: {level}"
                );
                assert!(wrong < -75.0, "{frames} at {rate}, pitch {pitch}: {wrong}");
            }
        }
    }
}

#[test]
fn a_clip_ends_where_its_length_says() {
    for rate in [8_000, 11_025, 22_050, 44_100, 96_000] {
        for pitch in [0.5, 1.0, 1.5, 4.0] {
            let samples = vec![0.5; rate as usize / 20];
            let length = samples.len() as f64 / f64::from(rate) * 48_000.0 / f64::from(pitch);
            let clip = Arc::new(Clip::new(samples, 1, rate).unwrap());
            let sound = play(&clip, false, 12_000, |_| pitch);
            let end = sound.iter().rposition(|value| *value != 0.0).unwrap() + 1;
            assert!(
                (end as f64 - length).abs() <= 1.5,
                "{rate} Hz, pitch {pitch}: {end}"
            );
            assert!((sound[length as usize / 2] - 0.5).abs() < 1e-5);
        }
    }
}

#[test]
fn the_filter_is_never_wider_than_the_step_needs() {
    for index in 0..=400 {
        let step = (f64::from(index) / 100.0).exp2();
        let filter = Pace::new(step, 1.0).filter();
        let stretch = (filter.number() as f64 / 8.0).exp2();
        assert!(stretch * 1.0027 >= step && stretch < step * 1.1, "{step}");
        assert!(filter.half() <= REACH);
    }
    assert_eq!(Pace::new(4.0, 100.0).step(), 16.0);
    assert_eq!(Pace::new(4.0, f32::INFINITY).step(), 4.0);
}

#[test]
fn broken_and_extreme_rates_stay_in_range() {
    let fast = Arc::new(Clip::new(vec![0.5; 5_000], 1, 768_000).unwrap());
    for clip in [fast, level(0.5, 1)] {
        for pitch in [f32::NAN, f32::INFINITY, -1.0, 0.0, 1e-9, 4.0, 1e9] {
            let sound = play(&clip, true, 4_800, |_| pitch);
            assert!(sound.iter().all(|value| value.abs() <= 1.5), "{pitch}");
        }
    }
}

#[test]
fn broken_and_extreme_ratios_stay_in_range() {
    for ratio in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0, -0.0, 0.0] {
        for rate in [
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            -1.0,
            0.0,
            1.0,
            4.0,
            100.0,
        ] {
            let pace = Pace::new(ratio, rate);
            assert_eq!(pace.step(), 0.0, "ratio={ratio}, rate={rate}");
            assert!(pace.step().is_sign_positive(), "ratio={ratio}, rate={rate}");
            assert_eq!(pace.stride(), 0, "ratio={ratio}, rate={rate}");
            assert_eq!(pace.filter().number(), 0, "ratio={ratio}, rate={rate}");
        }
    }
    for ratio in [100.0, f64::MAX] {
        let pace = Pace::new(ratio, 2.0);
        assert_eq!(pace.step(), FASTEST, "ratio={ratio}");
        assert_eq!(pace.stride(), FASTEST as i64 * WHOLE, "ratio={ratio}");
    }
}
