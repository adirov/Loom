use loom_audio_mixer::{BadFormat, Clip, Listener, Placement, ReadHead, synth};

#[test]
fn a_sound_is_read_to_its_end_once() {
    let mut head = ReadHead::new(10, 10, false, 0.2);
    assert_eq!(head.take(0), None);
    let parts = [head.take(5), head.take(5), head.take(5)];
    assert_eq!(parts, [Some(2..7), Some(7..10), None]);
}

#[test]
fn a_loop_goes_back_to_the_start() {
    let mut head = ReadHead::new(10, 10, true, 0.8);
    let parts = [head.take(6), head.take(6), head.take(6), head.take(6)];
    assert_eq!(parts, [Some(8..10), Some(0..6), Some(6..10), Some(0..6)]);
    assert_eq!(ReadHead::new(10, 10, true, 5.0).take(4), Some(0..4));
    assert_eq!(ReadHead::new(10, 10, false, -1.0).take(4), Some(0..4));
    assert_eq!(ReadHead::new(0, 10, true, 0.0).take(4), None);
}

#[test]
fn passing_is_the_same_as_taking() {
    for loops in [false, true] {
        for start in 0..=7 {
            for count in 0..40 {
                let mut taken = ReadHead::new(7, 1, loops, f64::from(start));
                let mut passed = taken;
                let mut left = count;
                while let Some(part) = taken.take(left) {
                    left -= part.len();
                }
                passed.pass(count);
                assert_eq!(passed, taken, "{loops} {start} {count}");
            }
        }
    }
}

#[test]
fn a_clip_needs_whole_frames_and_a_rate() {
    assert!(Clip::new(vec![0.0; 6], 2, 48_000).is_ok());
    let refused = [
        (0, 1, 48_000),
        (5, 2, 48_000),
        (6, 3, 48_000),
        (6, 0, 48_000),
        (6, 1, 0),
        (89_479, 1, 1),
    ];
    for (samples, channels, rate) in refused {
        let clip = Clip::new(vec![0.0; samples], channels, rate);
        assert_eq!(clip.err(), Some(BadFormat), "{samples} {channels} {rate}");
    }
    assert_eq!(Clip::check_format(2, 48_000, 3), Ok(()));
    assert_eq!(Clip::check_format(1, 1, 89_478), Ok(()));
    for (channels, rate, frames) in [
        (0, 48_000, 4),
        (3, 48_000, 4),
        (1, 0, 4),
        (1, 48_000, 0),
        (1, 1, 89_479),
        (1, 48_000, u32::MAX as usize),
    ] {
        assert_eq!(
            Clip::check_format(channels, rate, frames),
            Err(BadFormat),
            "{channels} {rate} {frames}"
        );
    }
    #[cfg(target_pointer_width = "64")]
    assert_eq!(
        Clip::check_format(1, 48_000, u32::MAX as usize + 1),
        Err(BadFormat)
    );
}

#[test]
fn a_placed_sound_gets_quieter_and_moves_to_its_side() {
    let near = Placement::new(0.0, Some([1.0, 0.0, 0.0]), 10.0, 1.0);
    let far = Placement::new(0.0, Some([-9.0, 0.0, 0.0]), 10.0, 1.0);
    assert!(near.pan > 0.0 && near.attenuation > 0.9);
    assert!(far.pan == -1.0 && far.attenuation < 0.1);
    let outside = Placement::new(0.0, Some([0.0, 11.0, 0.0]), 10.0, 1.0);
    assert_eq!(outside.attenuation, 0.0);
    let everywhere = Placement::new(0.3, None, 10.0, 1.0);
    assert_eq!((everywhere.pan, everywhere.attenuation), (0.3, 1.0));
    let right = Placement {
        pan: 1.0,
        attenuation: 1.0,
    }
    .point(&Listener::default());
    assert!((right[0] - 1.0).abs() < 1e-6 && right[2].abs() < 1e-6);
}

#[test]
fn every_built_in_sound_is_there_and_stays_in_range() {
    for name in synth::NAMES {
        let clip = synth::make(name).unwrap();
        let sound = clip.channel(0);
        assert!(sound.iter().all(|value| value.abs() <= 1.0), "{name}");
        assert!(sound.iter().any(|value| *value != 0.0), "{name}");
    }
    assert!(synth::LOOPS.iter().all(|name| synth::NAMES.contains(name)));
    assert!(synth::make("nothing").is_none());
}
