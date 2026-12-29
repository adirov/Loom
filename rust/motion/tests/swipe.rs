mod common;

use common::assert_near;
use loom_motion::*;

const FAR: f64 = f64::MAX;

fn layout(count: usize, direction: f64, has_icons: bool) -> SwipeLayout {
    let icon = SwipeIcon { size: Size { width: 64.0, height: 32.0 }, offset: 0.0, fits: true };
    let label = ButtonLabel { title: Size { width: 30.0, height: 13.0 }, icon: has_icons.then_some(icon) };
    let buttons = vec![label; count];
    let metrics = SwipeMetrics::fitting(70.0, &buttons, false, 14.0);
    SwipeLayout { metrics, buttons, direction, size: Size { width: 400.0, height: 70.0 }, scale: 2.0 }
}

fn dragged(translation: f64, is_destructive: bool) -> SwipeMotion {
    let mut motion = SwipeMotion::default();
    motion.configure(layout(2, -1.0, true).parameters(is_destructive));
    motion.begin(0.0);
    motion.change(translation, 0.0, FAR, false);
    motion
}

fn settle(motion: &mut SwipeMotion) {
    for _ in 0..1200 {
        if motion.is_at_rest() {
            break;
        }
        motion.advance(1.0 / 120.0);
    }
}

#[test]
fn the_release_point_and_speed_decide_whether_the_row_stays_open() {
    let open = dragged(0.0, false).parameters().open_distance();
    assert_eq!(open, 104.0);
    let releases =
        [(open / 2.0 + 1.0, 0.0, true), (open / 2.0 - 1.0, 0.0, false), (10.0, 60.0, true), (open, -60.0, false)];
    for (translation, velocity, stays) in releases {
        let mut motion = dragged(translation, false);
        assert!(!motion.end(translation, velocity, false, true));
        settle(&mut motion);
        assert_eq!(motion.state(), if stays { SwipeState::Open } else { SwipeState::Closed });
        assert_eq!(motion.body().value, if stays { open } else { 0.0 });
    }
}

#[test]
fn only_a_swipe_past_the_confirmation_distance_commits() {
    for is_destructive in [false, true] {
        let limit = dragged(0.0, is_destructive).parameters().confirmation_distance();
        assert_eq!(limit, if is_destructive { 371.0 } else { 210.0 });
        let mut before = dragged(limit - 1.0, is_destructive);
        let mut after = dragged(limit + 100.0, is_destructive);
        let mut cancelled = after.clone();
        assert!(!before.end(limit - 1.0, 0.0, false, true));
        assert_near(after.body().target, after.parameters().armed_distance() + 100_f64.powf(0.7), 0.001);
        assert!(after.end(limit + 100.0, 0.0, false, true));
        assert!(!cancelled.end(limit + 100.0, 0.0, true, true));
    }
    assert_near(dragged(-100.0, false).body().value, -100_f64.powf(0.7), 0.001);
}

#[test]
fn buttons_mirror_beside_the_row() {
    let mut buttons = Vec::new();
    for direction in [-1.0, 1.0] {
        let layout = layout(2, direction, true);
        let mut motion = dragged(104.0, false);
        motion.end(104.0, 0.0, false, true);
        settle(&mut motion);
        let header = layout.frame(&motion, &mut buttons);
        assert_eq!(header.offset, 104.0 * direction);
        assert_eq!(header.strip, Rect::new(if direction > 0.0 { 0.0 } else { 296.0 }, 0.0, 104.0, 70.0));
        assert_eq!(buttons.iter().map(|button| button.slot.mid_x()).collect::<Vec<_>>(), [28.0, 76.0]);
        assert_eq!(buttons.iter().map(|button| button.opacity).collect::<Vec<_>>(), [1.0, 1.0]);
        assert_eq!(buttons[0].icon.size, Size { width: 32.0, height: 16.0 });
        assert!(buttons[0].title.min_y() > buttons[0].background.max_y());
    }
    let plain = layout(1, -1.0, false);
    let mut motion = SwipeMotion::default();
    motion.configure(plain.parameters(false));
    motion.begin(0.0);
    motion.change(60.0, 0.0, FAR, false);
    plain.frame(&motion, &mut buttons);
    let ButtonFrame { icon, title, background, .. } = buttons[0];
    assert_eq!(icon, Rect::ZERO);
    assert!(background.min_x() <= title.min_x() && title.max_x() <= background.max_x());
    assert!(background.min_y() <= title.min_y() && title.max_y() <= background.max_y());
}

#[test]
fn only_a_move_without_any_height_is_sideways() {
    assert!(is_sideways(3.0, 0.0) && is_sideways(-0.5, 0.0));
    assert!(!is_sideways(3.0, 0.1) && !is_sideways(0.0, 0.0));
}

#[test]
fn a_spring_comes_to_rest_at_its_target_and_ignores_time_that_does_not_pass() {
    let mut spring = SwipeSpring::new(0.5, 1.0);
    spring.target = 80.0;
    let start = spring;
    for seconds in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        spring.advance(seconds);
        assert_eq!(spring, start);
    }
    for _ in 0..240 {
        spring.advance(1.0 / 120.0);
    }
    assert!(spring.is_at_rest());
    assert_eq!((spring.value, spring.velocity), (80.0, 0.0));
}

#[test]
fn a_caught_row_goes_on_from_the_place_where_it_is() {
    let mut motion = dragged(104.0, false);
    motion.end(104.0, 0.0, false, true);
    settle(&mut motion);
    motion.settle(0.0, 0.0, true, false);
    for _ in 0..6 {
        motion.advance(1.0 / 120.0);
    }
    let caught = motion.body().value;
    assert!(caught > 1.0 && caught < 104.0);
    motion.begin(0.0);
    motion.change(0.0, 0.0, FAR, false);
    assert_eq!(motion.body().value, caught);
    motion.change(10.0, 0.0, FAR, false);
    assert_near(motion.body().value, caught + 10.0, 1e-9);
    assert_near(motion.body().target, 10.0, 1e-9);
}

#[test]
fn a_swipe_that_reaches_the_edge_of_the_window_commits_earlier() {
    let mut motion = dragged(0.0, false);
    let limit = motion.parameters().confirmation_distance();
    motion.change(limit * 0.7, 0.0, 51.0, false);
    assert!(!motion.is_armed());
    motion.change(limit * 0.6, 0.0, 10.0, false);
    assert!(!motion.is_armed());
    motion.change(limit * 0.7, 0.0, 49.0, false);
    assert!(motion.is_armed());
    assert!(motion.end(limit * 0.7, 0.0, false, true));
}

#[test]
fn reduced_motion_puts_every_part_at_its_target() {
    let mut motion = dragged(0.0, false);
    motion.change(motion.parameters().confirmation_distance() + 50.0, 0.0, FAR, true);
    assert!(motion.is_armed() && motion.is_at_rest());
    assert_eq!(motion.expansion().value, 1.0);
    assert_eq!(motion.buttons()[1].opacity.value, 0.0);
}

#[test]
fn only_speed_toward_the_target_goes_over_to_the_spring() {
    assert_eq!(SwipeMotion::transferred_velocity(500.0, 0.0, 100.0), 500.0);
    assert_eq!(SwipeMotion::transferred_velocity(-500.0, 0.0, 100.0), 0.0);
    assert_eq!(SwipeMotion::transferred_velocity(500.0, 99.0, 100.0), 100.0);
    assert_eq!(SwipeMotion::transferred_velocity(500.0, 100.0, 100.0), 0.0);
}

#[test]
fn a_reset_row_keeps_its_measures() {
    let mut motion = dragged(104.0, false);
    let parameters = *motion.parameters();
    motion.reset();
    assert_eq!((motion.state(), motion.body().value), (SwipeState::Closed, 0.0));
    assert_eq!((*motion.parameters(), motion.buttons().len()), (parameters, 2));
}

#[test]
fn a_button_after_the_last_one_has_a_place_but_is_not_drawn() {
    let parameters = SwipeParameters { count: 1, ..*dragged(0.0, false).parameters() };
    let share = 0.95;
    let after = SwipeGeometry::at(1, parameters.confirmation_distance() * share, 0.0, &parameters);
    assert_near(after.opacity, 1.0 - share * 0.7, 1e-12);
    let mut motion = SwipeMotion::default();
    motion.configure(layout(4, -1.0, true).parameters(false));
    motion.settle(200.0, 0.0, false, false);
    for direction in [-1.0, 1.0] {
        let layout = layout(2, direction, true);
        for index in [2, 3, 9, usize::MAX] {
            assert_eq!(layout.button_frame(&motion, index, 200.0), ButtonFrame::default());
            assert!(!icon_plays_in(&motion, index, &layout, true));
        }
        assert!(icon_plays_in(&motion, 1, &layout, true));
    }
}

#[test]
fn targets_follow_a_catch_a_resize_and_a_new_release() {
    let mut motion = dragged(350., false);
    motion.settle(390., 50., true, true);
    let mut reference = motion.clone();
    for frame in 0..240 {
        for row in [&mut motion, &mut reference] {
            match frame {
                3 => row.begin(0.25),
                8 => row.change(-45., -120., FAR, false),
                10 => row.configure(layout(2, 1., false).parameters(true)),
                14 => row.configure(layout(3, 1., true).parameters(false)),
                20 => row.settle(100., 100., true, false),
                180 => row.settle(f64::INFINITY, 0., false, false),
                _ => {}
            }
        }
        reference.configure(*reference.parameters());
        reference.advance(1. / 120.);
        motion.advance(1. / 120.);
        assert_eq!(motion.buttons(), reference.buttons());
        assert_eq!(motion.expansion(), reference.expansion());
        assert_eq!(motion.state(), reference.state());
    }
}
