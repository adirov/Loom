#[path = "../../../platform/src/pacing.rs"]
mod pacing;

use pacing::Pacing;
use std::time::{Duration, Instant};

const FAST: Duration = Duration::from_nanos(8_333_333);
const SLOW: Duration = Duration::from_nanos(16_666_667);

fn micros(count: u64) -> Duration {
    Duration::from_micros(count)
}

fn following(interval: Duration) -> (Pacing, Instant) {
    let (mut pacing, start) = (Pacing::default(), Instant::now());
    pacing.ask(start);
    pacing.signal(start);
    pacing.show(start);
    pacing.ask(start + micros(100));
    pacing.signal(start + interval);
    assert_eq!(pacing.interval(), interval);
    (pacing, start + interval)
}

fn moved_for(count: usize, interval: Duration, ahead: Duration, work: impl Fn(u32) -> Duration, late: impl Fn(u32) -> Duration) -> Vec<u32> {
    let (mut pacing, start) = following(interval);
    pacing.told(interval);
    let place = |time: Instant| (time - start).div_duration_f64(interval);
    let (mut now, mut signal, mut shown) = (start, None, Vec::new());
    while shown.len() < count {
        if let Some(time) = pacing.show(now) {
            assert!((time - start).abs_diff(interval * place(time).round() as u32) < micros(1));
            shown.push(place(time).round() as u32);
            now += work(shown[shown.len() - 1]);
        }
        if pacing.ask(now) {
            signal = Some(place(now + ahead).floor() as u32 + 1);
        }
        let arrives = |refresh: u32| start + interval * refresh + late(refresh);
        let events = [Some(pacing.next(now)), signal.map(arrives)];
        now = events.into_iter().flatten().min().unwrap().max(now);
        if let Some(refresh) = signal.take_if(|refresh| arrives(*refresh) <= now) {
            pacing.signal(start + interval * refresh);
        }
    }
    shown
}

#[test]
fn a_moving_list_gets_one_frame_for_every_refresh() {
    for interval in [FAST, SLOW] {
        let shown = moved_for(1_000, interval, Duration::ZERO, |place| micros(1_500 + u64::from(place % 7) * 900), |refresh| micros(u64::from(refresh % 5) * 300));
        assert_eq!(shown, (0..1_000).collect::<Vec<_>>());
    }
}

#[test]
fn work_that_misses_a_refresh_starts_again_at_once_for_the_refresh_that_runs() {
    let shown = moved_for(6, FAST, Duration::ZERO, |place| if place == 2 { micros(20_000) } else { micros(3_000) }, |_| Duration::ZERO);
    assert_eq!(shown, [0, 1, 2, 4, 5, 6]);
}

#[test]
fn the_first_frame_is_never_put_off() {
    let refused = (0..10_000).filter(|_| Pacing::default().show(Instant::now()).is_none()).count();
    assert_eq!(refused, 0);
}

#[test]
fn the_next_frame_waits_for_the_interval() {
    let (mut pacing, start) = (Pacing::default(), Instant::now());
    assert!(pacing.show(start).is_some());
    assert!(pacing.show(start + micros(4_000)).is_none());
    assert!(pacing.show(start + SLOW).is_some());
}

#[test]
fn the_first_frame_after_rest_does_not_wait() {
    let (mut pacing, start) = following(FAST);
    pacing.show(start);
    let touched = start + Duration::from_secs(5) + micros(4_321);
    assert_eq!(pacing.show(touched), Some(touched));
    assert_eq!(pacing.show(touched + micros(200)), None);
}

#[test]
fn a_frame_shortly_before_a_refresh_takes_its_place() {
    let (mut pacing, start) = following(FAST);
    let touched = start + FAST * 100 - micros(500);
    assert_eq!(pacing.show(touched), Some(touched));
    assert!(pacing.ask(touched));
    pacing.signal(start + FAST * 100);
    assert_eq!(pacing.show(start + FAST * 100), None);
    assert!(pacing.ask(start + FAST * 100));
    pacing.signal(start + FAST * 101);
    assert_eq!(pacing.show(start + FAST * 101), Some(start + FAST * 101));
}

fn dragged_for(count: u32, interval: Duration, signal_late: Duration, move_late: impl Fn(u32) -> Duration) -> Vec<(u32, u32)> {
    let (mut pacing, start) = following(interval);
    let arrives = |place: u32| start + interval * place + move_late(place);
    let (mut now, mut signal, mut moved, mut shown) = (start, None, 0, Vec::new());
    while moved < count {
        if let Some(refresh) = signal.take_if(|refresh| start + interval * *refresh + signal_late <= now) {
            pacing.signal(start + interval * refresh);
        }
        while arrives(moved + 1) <= now {
            moved += 1;
            pacing.moved(now);
        }
        if let Some(time) = pacing.show(now) {
            shown.push(((time - start).div_duration_f64(interval).round() as u32, moved));
            now += micros(1_800);
        }
        if pacing.ask(now) {
            signal = Some((now - start).div_duration_f64(interval).floor() as u32 + 1);
        }
        let events = [Some(pacing.next(now)), signal.map(|refresh| start + interval * refresh + signal_late), Some(arrives(moved + 1))];
        now = events.into_iter().flatten().min().unwrap().max(now + micros(1));
    }
    shown
}

#[test]
fn a_frame_during_a_drag_shows_the_move_of_its_own_refresh() {
    for interval in [FAST, SLOW] {
        for signal_late in [micros(500), micros(1_300)] {
            let shown = dragged_for(500, interval, signal_late, |place| micros(800 + u64::from(place * 37 % 900)));
            let expected: Vec<_> = (2..=500).map(|place| (place, place)).collect();
            assert_eq!(shown[shown.len() - expected.len()..], expected);
        }
    }
}

#[test]
fn a_late_move_costs_one_frame_a_short_wait_and_the_next_one_nothing() {
    let shown = dragged_for(20, FAST, micros(500), |place| if place == 10 { micros(5_000) } else { micros(1_000) });
    assert_eq!(shown[shown.len() - 13..][..5], [(8, 8), (9, 9), (10, 9), (11, 11), (12, 12)]);
    assert!(shown[shown.len() - 8..].iter().all(|(refresh, moved)| refresh == moved));
}

#[test]
fn a_finger_that_rests_holds_back_two_frames_at_most() {
    let (mut pacing, start) = following(FAST);
    pacing.moved(start + micros(1_000));
    for place in 1..6 {
        let refresh = start + FAST * place;
        pacing.ask(refresh - micros(6_000));
        pacing.signal(refresh);
        let is_awaited = place < 3;
        assert_eq!(pacing.next(refresh), if is_awaited { refresh + FAST / 4 } else { refresh }, "{place}");
        assert_eq!(pacing.show(refresh), (!is_awaited).then_some(refresh));
        assert_eq!(pacing.show(refresh + FAST / 4).is_some(), is_awaited);
    }
}

#[test]
fn a_finger_that_left_holds_no_frame_back() {
    let (mut pacing, start) = following(FAST);
    pacing.moved(start + micros(1_000));
    pacing.left();
    let refresh = start + FAST;
    pacing.ask(refresh - micros(6_000));
    pacing.signal(refresh);
    assert_eq!(pacing.show(refresh), Some(refresh));
}

#[test]
fn the_first_move_after_rest_is_drawn_at_once() {
    let (mut pacing, start) = following(FAST);
    let touched = start + Duration::from_secs(2);
    pacing.moved(touched);
    assert_eq!(pacing.show(touched + micros(50)), Some(touched + micros(50)));
}

#[test]
fn the_interval_follows_the_screen_with_the_next_signal() {
    let (mut pacing, mut at) = following(FAST);
    for (interval, is_change) in [(FAST, false), (SLOW, true), (SLOW, false), (FAST, true), (micros(11_111), true)] {
        assert!(pacing.ask(at + micros(2_000)));
        at += interval;
        assert_eq!(pacing.signal(at), is_change);
        assert_eq!(pacing.interval(), interval);
    }
}

#[test]
fn a_signal_asked_for_late_or_after_a_pause_does_not_slow_the_screen_down() {
    let (mut pacing, start) = following(FAST);
    pacing.ask(start + micros(8_200));
    assert!(!pacing.signal(start + FAST * 2));
    pacing.ask(start + Duration::from_secs(3));
    assert!(!pacing.signal(start + Duration::from_secs(3) + FAST));
    pacing.ask(start + Duration::from_secs(3) + FAST);
    assert!(!pacing.signal(start + Duration::from_secs(9)));
    assert_eq!(pacing.interval(), FAST);
}

#[test]
fn a_signal_is_asked_for_once_until_it_comes() {
    let (mut pacing, start) = following(FAST);
    assert!(pacing.ask(start));
    assert!(!pacing.ask(start + micros(100)));
    pacing.signal(start + FAST);
    assert!(pacing.ask(start + FAST));
    assert!(!pacing.ask(start + Duration::from_millis(900)));
    assert!(pacing.ask(start + Duration::from_millis(1_100)));
}

#[test]
fn a_frame_is_never_earlier_than_a_timer_or_a_press_before_it_nor_ahead_of_the_time() {
    for interval in [FAST, SLOW] {
        for late in 0..400 {
            let (mut pacing, start) = following(interval);
            pacing.show(start);
            let woken = start + interval + micros(late * 517);
            pacing.worked(woken);
            let now = woken + micros(150);
            let mut time = None;
            for wait in 0..20 {
                let now = now + interval / 4 * wait;
                time = time.or_else(|| pacing.show(now).inspect(|time| assert!(*time <= now, "{late}")));
            }
            assert!(time.unwrap() >= woken, "{late}");
        }
    }
}

#[test]
fn a_film_of_30_pictures_gets_every_fourth_refresh_of_a_fast_screen() {
    const EARLY: Duration = Duration::from_millis(4);
    let (mut pacing, start) = following(FAST);
    let (mut due, mut pictures) = (start, Vec::new());
    for place in 1..400 {
        let refresh = start + FAST * place;
        pacing.ask(refresh - micros(6_000));
        pacing.signal(refresh);
        let now = refresh + micros(300 + u64::from(place % 5) * 200);
        let time = pacing.show(now).unwrap();
        if time >= due {
            pictures.push(place);
            due = time + FAST * 4 - EARLY;
        }
    }
    assert!(pictures.windows(2).all(|pair| pair[1] - pair[0] == 4), "{pictures:?}");
}

#[test]
fn a_faster_screen_is_followed_while_every_frame_is_late() {
    for work in [9_000, 13_000, 17_000, 21_000] {
        let (mut pacing, start) = following(SLOW);
        let (mut now, mut signal, mut shown) = (start, None, 0);
        assert!(pacing.told(FAST));
        while now < start + Duration::from_secs(2) {
            if pacing.show(now).is_some() {
                shown += 1;
                now += micros(work);
            }
            if pacing.ask(now) {
                signal = Some(start + FAST * ((now - start).div_duration_f64(FAST).floor() as u32 + 1));
            }
            now = [Some(pacing.next(now)), signal].into_iter().flatten().min().unwrap().max(now);
            if let Some(refresh) = signal.take_if(|refresh| *refresh <= now) {
                assert!(!pacing.signal(refresh));
            }
            assert!(!pacing.told(FAST));
        }
        assert!(shown + 2 >= 2_000_000 / work, "{work}: {shown}");
    }
}

#[test]
fn a_glide_goes_on_without_the_signal_and_catches_up_with_it() {
    for interval in [FAST, SLOW] {
        let (mut pacing, start) = following(interval);
        let (mut now, mut signal, mut shown) = (start, None, Vec::new());
        while now < start + Duration::from_secs(4) {
            if let Some(time) = pacing.show(now) {
                shown.push(time);
                now += micros(2_000);
            }
            if pacing.ask(now) {
                let refresh = start + interval * ((now - start).div_duration_f64(interval).floor() as u32 + 1);
                let is_lost = (Duration::from_secs(1)..Duration::from_secs(2)).contains(&(refresh - start));
                signal = (!is_lost).then_some(refresh);
            }
            now = [Some(pacing.next(now)), signal].into_iter().flatten().min().unwrap().max(now);
            if let Some(refresh) = signal.take_if(|refresh| *refresh <= now) {
                pacing.signal(refresh);
            }
        }
        let steps = |from: u64, until: u64| {
            let range = start + Duration::from_secs(from)..start + Duration::from_secs(until);
            shown.windows(2).filter(|pair| range.contains(&pair[0])).map(|pair| pair[1] - pair[0]).max().unwrap()
        };
        assert!(steps(0, 1) <= interval * 5);
        assert!(steps(1, 3) <= interval * 5, "{:?}", steps(1, 3));
        assert!(steps(3, 4) <= interval + micros(1), "{:?}", steps(3, 4));
        assert_eq!(pacing.interval(), interval);
    }
}

#[test]
fn work_that_ends_shortly_before_a_refresh_does_not_lose_it() {
    for interval in [FAST, SLOW] {
        let shown = moved_for(1_000, interval, micros(2_300), |place| interval - micros(100 + u64::from(place * 37 % 24) * 100), |refresh| micros(u64::from(refresh % 5) * 300));
        let lost = shown.windows(2).filter(|pair| pair[1] - pair[0] > 1).count();
        assert_eq!((lost, shown[0], shown[999]), (0, 0, 999));
    }
}

#[test]
fn a_signal_that_comes_after_all_starts_no_second_frame() {
    for early in [100, 700, 1_500, 2_300] {
        for off in [0, 150, 200, 250, 400] {
            let (mut pacing, start) = following(FAST);
            pacing.told(FAST);
            pacing.show(start);
            let (refresh, signal) = (start + FAST, start + FAST - micros(200) + micros(off));
            pacing.ask(refresh - micros(early));
            assert_eq!(pacing.next(refresh - micros(early)), refresh);
            assert_eq!(pacing.show(refresh), Some(refresh));
            pacing.signal(signal);
            for wait in [400, 2_000, 6_000, 8_000] {
                assert_eq!(pacing.show(refresh + micros(wait)), None, "{early} {off} {wait}");
            }
            assert_eq!(pacing.show(signal + FAST), Some(signal + FAST));
        }
    }
}

#[test]
fn a_signal_that_was_asked_for_in_time_leads() {
    let (mut pacing, start) = following(FAST);
    pacing.told(FAST);
    pacing.show(start);
    let asked = start + micros(5_000);
    pacing.ask(asked);
    assert!(pacing.next(asked) > start + FAST * 2);
    pacing.signal(start + FAST + micros(300));
    assert_eq!(pacing.show(start + FAST + micros(700)), Some(start + FAST + micros(300)));
}

fn frames_in_each_refresh(runs: &[(usize, Duration)], told_late: Option<Duration>, work: Duration) -> Vec<usize> {
    let (mut pacing, start) = following(FAST);
    let (mut screen, mut told) = (vec![start], Vec::new());
    for (count, interval) in runs {
        let first = screen[screen.len() - 1];
        told.extend(told_late.map(|late| (first + late, *interval)));
        screen.extend((1..=*count as u32).map(|place| first + *interval * place));
    }
    let place = |time: Instant| screen.partition_point(|refresh| *refresh <= time);
    let (mut now, mut signal, mut frames) = (start, None, vec![0; screen.len() - 1]);
    while place(now) < screen.len() - 1 {
        while let Some((_, interval)) = told.first().filter(|(at, _)| *at <= now) {
            pacing.told(*interval);
            told.remove(0);
        }
        if let Some(refresh) = signal.take_if(|refresh| *refresh + micros(500) <= now) {
            pacing.signal(refresh);
        }
        if let Some(time) = pacing.show(now) {
            frames[place(time + micros(1_000)) - 1] += 1;
            now += work;
        }
        if pacing.ask(now) {
            signal = screen.get(place(now + micros(2_000))).copied();
        }
        let events = [Some(pacing.next(now)), signal.map(|refresh| refresh + micros(500)), told.first().map(|(at, _)| *at)];
        now = events.into_iter().flatten().min().unwrap().max(now);
    }
    frames.truncate(screen.len() - 4);
    frames
}

#[test]
fn a_worked_out_start_does_not_drift_away_from_the_screen() {
    for off in [-20_000, -8_000, 0, 8_000, 20_000] {
        let interval = Duration::from_nanos((8_333_333_i64 + off) as u64);
        let frames = frames_in_each_refresh(&[(3_000, interval)], Some(Duration::ZERO), micros(7_700));
        assert_eq!(frames.iter().position(|count| *count != 1), None, "{off}");
    }
}

#[test]
fn a_change_of_the_screen_costs_one_frame_at_most() {
    const REST: Duration = Duration::from_nanos(41_666_667);
    let runs = [(100, FAST), (100, SLOW), (50, REST), (100, FAST), (50, REST), (100, SLOW), (100, FAST)];
    let changes = [100_usize, 200, 250, 350, 400, 500];
    for work in [3_000, 6_500, 7_700, 8_200] {
        for late in [0, 1_000, 5_000] {
            let frames = frames_in_each_refresh(&runs, Some(micros(late)), micros(work));
            for change in changes {
                let near = frames[change - 2..change + 3].iter().sum::<usize>();
                assert!((4..=6).contains(&near), "{work} {late}: {near} at {change}");
            }
            let other = (0..frames.len()).filter(|place| changes.iter().all(|change| !(change - 2..change + 3).contains(place)));
            assert_eq!(other.filter(|place| frames[*place] != 1).collect::<Vec<_>>(), [], "{work} {late}");
        }
    }
}

#[test]
fn nothing_is_worked_out_from_an_interval_that_was_only_measured() {
    for work in [3_000, 6_500, 7_700] {
        let frames = frames_in_each_refresh(&[(300, SLOW)], None, micros(work));
        assert_eq!(frames[3..].iter().position(|count| *count != 1), None, "{work}");
    }
}

#[test]
fn a_caret_that_blinks_wakes_the_app_for_its_frame_and_the_signal_only() {
    const BLINKS: u32 = 200;
    for work in [1_000, 6_000, 7_700, 8_200] {
        let (mut pacing, start) = following(FAST);
        pacing.told(FAST);
        let (mut now, mut signal, mut wants_frame, mut blinks, mut wakes, mut frames) = (start, None, false, 0, 0, 0);
        let blink = |place: u32| start + micros(501_700) * (place + 1);
        while blinks < BLINKS || signal.is_some() {
            if blinks < BLINKS && blink(blinks) <= now {
                (blinks, wants_frame) = (blinks + 1, true);
            }
            if let Some(refresh) = signal.take_if(|refresh| *refresh <= now) {
                pacing.signal(refresh);
            }
            if wants_frame && pacing.ask(now) {
                signal = Some(start + FAST * ((now + micros(2_000) - start).div_duration_f64(FAST).floor() as u32 + 1));
            }
            if wants_frame && pacing.show(now).is_some() {
                (frames, wants_frame) = (frames + 1, false);
                now += micros(work);
            }
            let events = [wants_frame.then(|| pacing.next(now)), signal, (blinks < BLINKS).then(|| blink(blinks))];
            let Some(event) = events.into_iter().flatten().min() else { break };
            now = event.max(now);
            wakes += 1;
        }
        assert_eq!((frames, wakes), (BLINKS, BLINKS * 2), "{work}");
    }
}
