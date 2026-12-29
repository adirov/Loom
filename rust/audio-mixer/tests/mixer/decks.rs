use loom_audio_mixer::Decks;

fn playing(fade: f64, looping: bool) -> Decks {
    let mut decks = Decks::default();
    assert_eq!(decks.play(0.0, fade, 1.0, looping, 1.0), 0);
    decks
}

fn active(decks: &Decks) -> [bool; 2] {
    [decks.decks[0].active, decks.decks[1].active]
}

fn volumes(decks: &Decks) -> [f32; 2] {
    [decks.decks[0].volume, decks.decks[1].volume]
}

#[test]
fn a_crossfade_ramps_both_decks_and_frees_the_old_one() {
    let mut decks = playing(0.0, true);
    assert_eq!(volumes(&decks), [1.0, 0.0]);
    assert_eq!(decks.play(1.0, 0.5, 0.8, true, 1.0), 1);
    assert_eq!(volumes(&decks), [1.0, 0.0]);
    decks.step(1.25, false);
    assert_eq!(volumes(&decks), [0.5, 0.4]);
    assert_eq!(active(&decks), [true, true]);
    decks.step(1.5, false);
    assert_eq!(volumes(&decks), [0.0, 0.8]);
    assert_eq!((active(&decks), decks.fading), ([false, true], false));
}

#[test]
fn a_new_track_without_a_fade_replaces_the_old_one_at_once() {
    let mut decks = playing(0.0, true);
    decks.play(1.0, 0.0, 1.0, true, 1.0);
    assert_eq!(
        (active(&decks), volumes(&decks)),
        ([false, true], [0.0, 1.0])
    );
}

#[test]
fn a_fade_out_stops_at_once_when_asked() {
    let mut decks = playing(0.0, true);
    decks.stop(10.0, 0.0, false);
    decks.step(0.1, false);
    assert!(decks.decks[0].volume > 0.9 && !decks.named);
    decks.stop(0.0, 0.1, false);
    assert_eq!((active(&decks), volumes(&decks)), ([false; 2], [0.0; 2]));
}

#[test]
fn a_fade_out_takes_a_shorter_fade_and_is_not_prolonged() {
    let mut decks = playing(0.0, true);
    decks.stop(10.0, 0.0, false);
    decks.stop(0.2, 0.1, false);
    assert_eq!((decks.fade_start, decks.fade_length), (0.1, 0.2));
    decks.stop(0.5, 0.2, false);
    assert_eq!((decks.fade_start, decks.fade_length), (0.1, 0.2));
    decks.step(0.4, false);
    assert_eq!(active(&decks), [false; 2]);
}

#[test]
fn a_stop_while_paused_is_at_once() {
    let mut decks = playing(0.0, true);
    decks.stop(1.0, 0.0, true);
    assert_eq!((active(&decks), decks.fading), ([false; 2], false));
}

#[test]
fn a_track_that_does_not_loop_ends_and_is_forgotten() {
    let mut decks = playing(0.0, false);
    assert!(decks.is_playing(1.0, false));
    assert!(!decks.is_playing(1.1, false));
    assert!(decks.is_playing(1.1, true));
    decks.end_finished(1.1, true);
    assert!(decks.named);
    decks.end_finished(1.1, false);
    assert_eq!((decks.named, active(&decks)), (false, [false; 2]));
}

#[test]
fn a_fade_whose_tracks_both_ended_takes_its_final_volumes() {
    let mut decks = playing(0.0, false);
    decks.play(0.5, 10.0, 0.7, false, 1.0);
    decks.step(2.0, false);
    assert_eq!((decks.fading, volumes(&decks)), (false, [0.0, 0.7]));
}

#[test]
fn the_same_track_takes_a_new_volume_in_or_out_of_a_fade() {
    let mut decks = playing(0.0, true);
    decks.again(0.3);
    assert_eq!(volumes(&decks), [0.3, 0.0]);
    decks.play(0.0, 1.0, 1.0, true, 1.0);
    decks.again(0.5);
    decks.step(1.0, false);
    assert_eq!(volumes(&decks), [0.0, 0.5]);
}

#[test]
fn looping_turns_off_from_the_place_the_track_is_at() {
    let mut decks = playing(0.0, true);
    assert_eq!(decks.set_looping(true, 2.25, 1.0), None);
    assert_eq!(decks.set_looping(false, 2.25, 1.0), Some(0.25));
    assert_eq!((decks.decks[0].began, decks.decks[0].ends), (2.0, 3.05));
    assert_eq!(decks.set_looping(true, 2.5, 0.0), None);
}

#[test]
fn a_pause_moves_the_ends_and_the_fade() {
    let mut decks = playing(0.0, false);
    decks.stop(1.0, 0.0, false);
    decks.resume(5.0);
    assert_eq!((decks.decks[0].ends, decks.fade_start), (6.05, 5.0));
    decks.delay(0, 1.0);
    assert_eq!((decks.decks[0].began, decks.decks[0].ends), (6.0, 7.05));
    decks.restart(9.0, 1.0);
    assert_eq!((decks.decks[0].began, decks.decks[0].ends), (9.0, 10.0));
}
