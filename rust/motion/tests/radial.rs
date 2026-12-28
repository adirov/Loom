mod common;

use common::assert_near;
use loom_motion::*;
use std::f64::consts::FRAC_PI_2;

fn state(glyph: Glyph, progress: f64) -> RadialState {
    RadialState { glyph, progress, force: false }
}

#[test]
fn radial_glyph_geometry_matches_swift_scaling_and_morphing() {
    let arrow = RadialProgressGlyphGeometry::arrow(20.);
    assert_eq!(arrow.line_width, 1.3);
    assert_near(arrow.stem.length(), 6.2, 1e-12);
    let center = RadialProgressGlyphGeometry::ring_center(51., 2.);
    assert_eq!(center, Point { x: 25.5, y: 25.5 });
    assert_eq!(RadialProgressGlyphGeometry::ring_path_diameter(40., 2., true), 34.);
    let cross = RadialProgressGlyphGeometry::cross(40., 10.);
    assert_eq!(cross.line_width, 2.);
    let middle = RadialProgressGlyphGeometry::morph(40., 10., 0.5);
    assert_eq!(middle.line_width, 2.);
    assert_eq!(middle.stem.from, Point { x: 20., y: 16.8 });
}

fn fetching() -> RadialProgress {
    let mut model = RadialProgress::default();
    model.set(state(Glyph::Fetching, 0.4), false, 0.0, false);
    model
}

fn flowing() -> RadialProgress {
    let mut model = RadialProgress::default();
    model.set(state(Glyph::Remote, 0.0), false, 0.0, false);
    model.set(state(Glyph::Fetching, 0.4), true, 1.0, false);
    model
}

#[test]
fn names_of_glyphs_match_the_states_of_the_host() {
    assert_eq!(Glyph::named("download", None), Glyph::Remote);
    assert_eq!(Glyph::named("cancel", None), Glyph::Fetching);
    assert_eq!(Glyph::named("done", None), Glyph::Success);
    assert_eq!(Glyph::named("icon", Some(7)), Glyph::Icon(7));
    assert_eq!(Glyph::named("icon", None), Glyph::None);
    assert_eq!(Glyph::named("unknown", Some(7)), Glyph::None);
}

fn track(from: f64, start: f64, delay: f64, duration: f64) -> RingTrack {
    RingTrack { from, to: 0.0, start, delay, duration, curve: RingCurve::Linear }
}

#[test]
fn an_instant_change_waits_for_its_delay() {
    let track = track(1.0, 10.0, 2.0, 0.0);
    assert_eq!((track.value(11.0), track.is_finished(11.0)), (1.0, false));
    assert_eq!((track.value(12.0), track.is_finished(12.0)), (0.0, true));
}

#[test]
fn a_finished_track_gives_its_exact_target() {
    let track = track(1.0, 100.0, 0.0, 0.3);
    assert_eq!(track.value(track.end()), 0.0);
    assert_near(track.value(100.15), 0.5, 1e-10);
}

fn same(a: &[f64], b: &[f64]) -> bool {
    a.iter().map(|number| number.to_bits()).eq(b.iter().map(|number| number.to_bits()))
}

#[test]
fn a_model_that_went_through_its_numbers_moves_on_in_the_same_way() {
    let glyphs = [Glyph::Remote, Glyph::Fetching, Glyph::Icon(2), Glyph::Play, Glyph::Fetching, Glyph::Remote];
    for (animated, reduced) in [(true, false), (true, true), (false, false)] {
        let mut model = RadialProgress::default();
        let mut copy = model;
        for step in 0..240 {
            let time = f64::from(step) / 60.0;
            if step % 17 == 0 {
                let next = state(glyphs[step as usize / 17 % glyphs.len()], f64::from(step) / 240.0);
                model.set(next, animated, time, reduced);
                copy.set(next, animated, time, reduced);
            }
            model.advance(time);
            copy.advance(time);
            copy = RadialProgress::from_numbers(&copy.numbers()).unwrap();
            assert!(same(&model.numbers(), &copy.numbers()));
            for (frame, other) in model.frames(time).iter().zip(copy.frames(time).iter()) {
                assert!(same(&frame.numbers(), &other.numbers()));
            }
        }
    }
}

#[test]
fn numbers_that_are_no_model_are_refused() {
    let whole = flowing().numbers();
    assert!(RadialProgress::from_numbers(&whole).is_some());
    for (place, wrong) in [(7, -1.0), (7, 0.5), (7, f64::NAN), (7, 1e300), (14, -2.0), (14, f64::NAN)] {
        let mut numbers = whole;
        numbers[place] = wrong;
        assert!(RadialProgress::from_numbers(&numbers).is_none());
    }
    for track in 0..5 {
        for wrong in [-1.0, 1.5, 5.0, f64::NAN, f64::INFINITY] {
            let mut numbers = whole;
            numbers[32 + track * RingTrack::NUMBERS] = wrong;
            assert!(RadialProgress::from_numbers(&numbers).is_none());
        }
    }
}

#[test]
fn a_download_flows_into_the_ring_and_settles_on_its_progress() {
    let mut model = flowing();
    assert!(model.flow_track().is_some() && model.morph_track().is_some() && model.is_animating());
    model.advance(1.1);
    assert!(Frame::new(&model, 1.1).body.flow.is_some());
    model.advance(3.0);
    assert!(!model.is_animating());
    assert_near(model.ring().shown_progress(), 0.4, 0.0001);
    assert_near(model.ring().alpha(), 1.0, 0.0001);
    assert!(model.is_rotating());
}

#[test]
fn a_stopped_download_ends_the_ring_and_its_rotation() {
    let mut model = RadialProgress::default();
    model.set(state(Glyph::Fetching, 0.7), false, 0.0, false);
    assert!(model.is_rotating());
    model.set(state(Glyph::Remote, 0.0), true, 1.0, false);
    model.advance(2.0);
    assert_near(model.ring().alpha(), 0.0, 0.0001);
    assert_near(model.ring().shown_progress(), 0.0, 0.0001);
    assert!(!model.is_rotating() && !model.is_animating());
}

#[test]
fn the_flow_path_leads_through_the_stem_into_the_ring() {
    let model = RadialProgress::default();
    let mut cache = FlowCache::default();
    let path = cache.path(40.0, model.ring_center(), model.ring_radius()).clone();
    assert_eq!(path.measure.diameter, 40.0);
    assert_near(path.measure.radius, model.ring_radius(), 0.0001);
    assert!(path.total() > path.measure.entry_distance && path.measure.entry_distance > path.measure.stem_length);
    assert_eq!(path.measure, FlowMeasure::new(40.0, model.ring_center(), model.ring_radius()));
    for diameter in 1..20 {
        cache.path(f64::from(diameter), model.ring_center(), 9.0);
    }
    assert_eq!(*cache.path(40.0, model.ring_center(), model.ring_radius()), path);
}

#[test]
fn frames_stop_at_the_end_of_every_track() {
    let mut model = fetching();
    model.set(state(Glyph::Play, 0.0), true, 1.0, false);
    let frames = model.frames(1.1);
    assert!(frames.is_sorted_by(|a, b| a.time < b.time));
    assert_eq!((frames.len(), frames[0].time, frames[3].time), (4, 1.1, model.horizon()));
    assert_eq!(frames[3].ring().alpha, 0.0);
    assert!(frames[0].body.old.is_some() && frames[3].body.old.is_none());
    assert_eq!(model.frames(5.0).len(), 1);
    assert_eq!(model.frame(model.horizon()).body.content, Content::Glyph(Glyph::Play));
    assert!(model.swap_track().is_some());
}

#[test]
fn the_ring_spins_until_the_frame_that_hides_it() {
    let mut model = fetching();
    let endless = Spin::new(&model.frames(0.0)).unwrap();
    assert_eq!((endless.begin, endless.duration, Spin::TURN), (0.0, f64::INFINITY, 2.0));
    model.set(state(Glyph::Play, 0.0), true, 1.0, false);
    let last = Spin::new(&model.frames(1.0)).unwrap();
    assert_eq!(last.begin, 0.0);
    assert_near(last.duration, model.ring().alpha_track().unwrap().end(), 1e-9);
    model.advance(3.0);
    assert!(Spin::new(&model.frames(3.0)).is_none() && Spin::new(&[]).is_none());
}

#[test]
fn a_flow_spins_from_the_angle_where_the_arrow_enters_the_ring() {
    let mut model = flowing();
    let spin = Spin::new(&model.frames(1.0)).unwrap();
    assert_eq!(spin.begin, model.flow_track().unwrap().end());
    assert_near(spin.from, model.flow().entry_angle + FRAC_PI_2, 1e-9);
    assert_eq!(spin.duration, f64::INFINITY);
}

#[test]
fn a_spin_turns_once_in_two_seconds_and_stands_still_outside_its_time() {
    let spin = Spin { begin: 10.0, from: 0.25, duration: 5.0 };
    assert_eq!([9.9, 15.0, f64::NAN].map(|time| spin.angle(time)), [0.0; 3]);
    assert_near(spin.angle(10.0), 0.25, 1e-12);
    assert_near(spin.angle(10.5), 0.25 + FRAC_PI_2, 1e-12);
    assert_near(spin.angle(12.5), 0.25 + FRAC_PI_2, 1e-12);
}

#[test]
fn reduced_motion_keeps_a_change_of_glyph_still_until_it_ends() {
    for reduced in [true, false] {
        let mut model = fetching();
        model.set(state(Glyph::Play, 0.0), true, 1.0, reduced);
        model.set(state(Glyph::Play, 0.5), false, 1.05, false);
        let body = model.frame(1.1).body;
        assert!(body.old.is_some() && body.alpha > 0.0 && body.alpha < 1.0);
        assert_eq!((body.scale == 1.0, body.old_scale == 1.0), (reduced, reduced));
    }
}

#[test]
fn a_fading_ring_keeps_its_picture_and_a_mask_is_removed_at_rest() {
    let key = |alpha: f64| RingKey { alpha, progress: 0.3 };
    let arc = |alpha: f64, opacity: f64| RingPicture::Arc { ring: key(alpha), opacity };
    let picture = |alpha, cutout, masked, resting| RingPicture::new(key(alpha), cutout, masked, resting);
    assert_eq!(picture(0.5, false, false, false), arc(1.0, 0.5));
    assert_eq!(picture(1.0, false, false, false), arc(1.0, 1.0));
    assert_eq!(picture(0.0, false, false, true), arc(0.0, 1.0));
    assert_eq!(picture(0.5, true, false, false), RingPicture::Cut(key(0.5)));
    assert_eq!(picture(1.0, true, true, true), RingPicture::Cut(key(1.0)));
    assert_eq!(picture(0.0, true, true, false), RingPicture::Cut(key(0.0)));
    assert_eq!(picture(0.0, true, false, false), RingPicture::Unchanged);
    assert_eq!(picture(0.0, true, true, true), RingPicture::Uncut);
    assert_eq!(picture(0.0, true, false, true), RingPicture::Uncut);
}

#[test]
fn the_ring_turns_once_until_it_stops_and_again_when_its_layer_lost_the_turn() {
    let spin = Spin::new(&fetching().frames(0.0)).unwrap();
    let mut state = SpinState::default();
    assert_eq!(state.change(None, false), SpinChange::Keep);
    assert_eq!(state.change(Some(spin), false), SpinChange::Turn(spin));
    assert_eq!(state.change(Some(spin), true), SpinChange::Keep);
    assert_eq!(state.shown(), Some(spin));
    assert_eq!(state.change(Some(spin), false), SpinChange::Turn(spin));
    assert_eq!(state.change(None, true), SpinChange::Stop);
    assert_eq!(state.shown(), None);
    assert_eq!(state.change(None, true), SpinChange::Keep);
}
