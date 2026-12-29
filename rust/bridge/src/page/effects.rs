use loom_runtime::{page::Page, session::Input};

pub(super) fn sync(page: &mut Page<'_>) {
    for number in page.number_effects(crate::reels::effect_begin, |number| crate::reels::effect_note(number, 0)) {
        crate::reels::effect_end(number);
    }
}

pub fn effect_seen(number: u64, has_ended: bool, has_failed: bool) {
    crate::reels::effect_note(number, if has_ended { crate::reels::ENDED } else { 0 } | if has_failed { crate::reels::FAILED } else { 0 });
}

pub(super) fn hears(page: &Page<'_>, value: Input<'_>) -> bool {
    let Input::List([Input::Int(3), Input::Int(instance), Input::Int(36), Input::List([Input::Record(fields)])]) = value else { return false };
    let Some(instance) = u32::try_from(*instance).ok().filter(|&instance| super::host::effect_instance(0) & instance == super::host::effect_instance(0)) else { return false };
    let flags = match fields.iter().find(|field| field.0 == "event") {
        Some((_, Input::Text("end"))) => crate::reels::ENDED,
        Some((_, Input::Text("failed"))) => crate::reels::FAILED,
        _ => 0,
    };
    if let Some(number) = page.snapshot().ok().and_then(|snapshot| super::host::effect_number(&snapshot, instance)) {
        crate::reels::effect_note(number, flags);
    }
    true
}

pub(super) fn close(page: &mut Page<'_>) {
    for number in page.drain_effects() {
        crate::reels::effect_end(number);
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Output, PageHandle, find, motion_tests, perform};
    use crate::reels::{ENDED, FAILED, effect_count};
    use loom_runtime::{model::Value, session::Event};

    fn page() -> u64 {
        page_with("")
    }

    fn page_with(guarded: &str) -> u64 {
        let many = (0..66).map(|_| r#"effects.play("frames:a:loop", "seat", ["then": "missed"])"#).collect::<Vec<_>>().join("\n");
        let flood = many.repeat(5);
        let id = motion_tests::test_page(&format!(r##"import effects
            state done = 0
            state missed = 0
            state sides = [1, 1, 1, 1, 1]
            state digits = "11111111111111111111111111111111111111111111111111111111111111111"
            VStack {{
                Rect().frame(width: 40, height: 20).id("seat")
                Rect().frame(width: 10, height: 10).id("start")
                {guarded}
            }}
            on play() {{ effects.play("frames:a:once", "seat", ["then": "finished", "duration": 2, "size": 8, "anchor": "top"]) }}
            on host() {{
                effects.play("sticker", "seat", ["then": "finished"])
                effects.fly("sticker", "start", "seat")
                effects.play("frames:a:once", "seat")
            }}
            on fly() {{ effects.fly("frames:a:loop", "start", "seat", ["then": "finished", "duration": 1]) }}
            on rect() {{ effects.fly("frames:a:once", [0, 0, 10, 10], "seat", ["then": "finished"]) }}
            on lost() {{
                effects.play("frames:a:once", "nowhere", ["then": "finished"])
                effects.fly("frames:a:once", "nowhere", "seat", ["then": "finished"])
                effects.fly("frames:a:once", [0, 0, 10], "seat", ["then": "finished"])
                effects.play("frames:a:once", "seat", ["then": "finished", "size": 0])
                effects.play("frames:a:once", "seat", ["then": "unknown"])
            }}
            on worded() {{
                effects.play("frames:a:once", "seat", ["then": "finished", "size": "8", "duration": true])
                effects.play("frames:a:once", "", ["then": "finished"])
            }}
            on grow() {{
                sides = sides + sides
                digits = digits + digits
            }}
            on long() {{
                effects.fly("frames:a:once", sides, "seat", ["then": "finished"])
                effects.play("frames:a:once", "seat", ["then": "finished", "size": digits, "duration": digits])
            }}
            on bare() {{ effects.play("frames:a", "seat", ["then": "finished"]) }}
            on many() {{
                {many}
            }}
            on flood() {{
                {flood}
            }}
            on wild() {{
                effects.play("frames:a:once", "seat", ["then": "finished", "size": "nan"])
                effects.play("frames:a:once", "seat", ["then": "finished", "size": [8, "inf"]])
                effects.play("frames:a:once", "seat", ["then": "finished", "duration": "inf"])
                effects.play("frames:a:once", "seat", ["then": "finished", "inset": "-inf"])
                effects.fly("frames:a:once", "start", "seat", ["then": "finished", "elevation": "nan"])
                effects.fly("frames:a:once", "start", "seat", ["then": "finished", "scale": "inf"])
            }}
            on huge() {{ effects.play("frames:a:once", "seat", ["then": "finished", "size": 100000, "duration": 100000]) }}
            on finished() {{ done = done + 1 }}
            on missed() {{ missed = missed + 1 }}
        "##));
        let int = |n: usize| [&[3][..], &n.to_le_bytes()].concat();
        let text = |s: &str| [&[5][..], &(s.len() as u32).to_le_bytes(), s.as_bytes()].concat();
        let list = |items: &[Vec<u8>]| [&[6][..], &(items.len() as u32).to_le_bytes(), &items.concat()].concat();
        let bound = [("effects.play", 2), ("effects.fly", 3)].map(|(name, least)| list(&[text(name), int(1), int(0), int(least), int(least + 1)]));
        let packet = [b"LPS1LPI1".to_vec(), list(&[text("bindings"), list(&bound)])].concat();
        assert_eq!(super::super::step(id, Some(&packet), Output::Advance).state, crate::DONE);
        id
    }

    struct Seen {
        hosted: Vec<String>,
        running: Vec<(u64, String, [f64; 4], bool)>,
        counts: [i64; 2],
        moves: bool,
        due: f64,
    }

    fn at(id: u64, now: f64, handler: Option<&str>, reduces_motion: bool) -> Seen {
        let handle = find::<PageHandle>(id).unwrap();
        let mut guard = handle.lock().unwrap();
        let live = guard.as_mut().unwrap();
        live.surface.now = now;
        live.surface.reduces_motion = reduces_motion;
        let events: Vec<_> = handler.map(|name| Event::Handler(name, &[])).into_iter().collect();
        perform(live, live.surface, &events, &[], Output::Advance).unwrap();
        let (moves, due) = live.page.schedule_without(false);
        let s = live.page.snapshot().unwrap();
        let name = |function: u32| s.session.document().functions.get(function as usize).and_then(|id| s.session.document().constants.string(*id)).unwrap().to_owned();
        let count = |slot: usize| match s.session.state()[slot] {
            Value::Int(count) => count,
            _ => -1,
        };
        Seen {
            hosted: s.session.effects().iter().filter_map(|effect| match effect {
                loom_runtime::host::Effect::Action { function, .. } => Some(name(*function)),
                _ => None,
            }).collect(),
            running: s.effects.iter().map(|effect| {
                let frame = effect.frame_at(now);
                (effect.number, effect.name.clone(), [frame.x, frame.y, frame.width, frame.height], effect.flies())
            }).collect(),
            counts: [count(0), count(1)],
            moves,
            due,
        }
    }

    fn seat(id: u64, name: &str) -> [f64; 4] {
        let handle = find::<PageHandle>(id).unwrap();
        let mut guard = handle.lock().unwrap();
        let live = guard.as_mut().unwrap();
        let instance = live.page.named_instance(name).unwrap();
        let frame = live.page.inspected_frame(instance).unwrap();
        [frame.x, frame.y, frame.width, frame.height]
    }

    fn noted(id: u64, number: u64, flags: u32) -> bool {
        let handle = find::<PageHandle>(id).unwrap();
        let mut guard = handle.lock().unwrap();
        let is_over = crate::reels::effect_note(number, flags);
        super::sync(&mut guard.as_mut().unwrap().page);
        is_over
    }

    extern "C" fn sink(_: usize, _: u32, _: u64, _: u64, _: u32, _: &crate::mac_display::Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
        true
    }

    fn mounted(id: u64, handle: u64) -> Vec<(u32, String, [f64; 4], bool)> {
        assert!(crate::mac_display::present(handle, id, 2., 0, sink).is_some());
        crate::mac_display::effects::mounted(handle)
    }

    fn told(id: u64, instance: u32, event: &str) {
        let int = |n: i64| [&[3][..], &n.to_le_bytes()].concat();
        let text = |s: &str| [&(s.len() as u32).to_le_bytes()[..], s.as_bytes()].concat();
        let list = |items: &[Vec<u8>]| [&[6][..], &(items.len() as u32).to_le_bytes(), &items.concat()].concat();
        let record = [&[7][..], &1u32.to_le_bytes(), &text("event"), &[5], &text(event)].concat();
        let heard = list(&[int(3), int(i64::from(instance)), int(36), list(&[record])]);
        let mut packet = motion_tests::packet(None, None);
        packet.truncate(packet.len() - 10);
        packet.extend([list(&[heard]), list(&[])].concat());
        assert_eq!(super::super::step(id, Some(&packet), Output::Advance).state, crate::DONE);
    }

    #[test]
    fn the_mac_display_mounts_a_running_frames_effect_at_its_rect_until_its_layer_says_it_ended() {
        let id = page();
        let handle = crate::mac_display::open().id;
        at(id, 1., None, false);
        assert!(mounted(id, handle).is_empty());
        let seen = at(id, 1., Some("play"), false);
        let (number, name, frame, _) = seen.running[0].clone();
        let instance = super::super::host::effect_instance(number);
        assert_eq!(mounted(id, handle), [(instance, name.clone(), frame, false)]);
        let mut bytes = [0u8; 64];
        let answer = super::super::element_into(id, instance, &mut bytes);
        let leaf = [&[loom_runtime::layout::tree::Kind::Media as u8][..], &1u32.to_le_bytes(), &29u16.to_le_bytes(), &[5], &(name.len() as u32).to_le_bytes(), name.as_bytes()].concat();
        assert_eq!((answer.state, &bytes[..answer.length]), (crate::DONE, &leaf[..]));
        assert_eq!(super::super::element_into(id, instance ^ 1, &mut bytes).state, crate::REFUSED_ANSWER.state);
        told(id, instance, "frame");
        told(id, instance ^ 1, "end");
        assert_eq!(mounted(id, handle).len(), 1);
        let flight = at(id, 1., Some("fly"), false).running[1].clone();
        let flying = super::super::host::effect_instance(flight.0);
        assert_eq!(mounted(id, handle)[1], (flying, flight.1, flight.2, false));
        told(id, flying, "end");
        told(id, instance, "end");
        let seen = at(id, 1.5, None, false);
        assert_eq!((seen.running.len(), seen.counts[0], effect_count()), (1, 1, 1));
        let moved = mounted(id, handle);
        assert_eq!((moved.len(), moved[0].0, moved[0].2 == seen.running[0].2, moved[0].2 != flight.2), (1, flying, true, true));
        told(id, flying, "failed");
        assert_eq!((at(id, 1.6, None, false).counts[0], effect_count()), (2, 0));
        assert!(mounted(id, handle).is_empty());
        at(id, 2., Some("lost"), false);
        assert_eq!(mounted(id, handle).len(), 1);
        assert_eq!((at(id, 9., None, false).running.len(), mounted(id, handle).len()), (0, 0));
        assert!(crate::free(handle) && crate::free(id));
    }

    #[test]
    fn the_mac_display_keeps_an_effect_of_a_page_with_guarded_content_out_of_captures() {
        let id = page_with("Rect().frame(width: 5, height: 5).preventsCapture()");
        let handle = crate::mac_display::open().id;
        at(id, 1., None, false);
        assert!(mounted(id, handle).is_empty());
        let seen = at(id, 1., Some("play"), false);
        let (number, name, frame, _) = seen.running[0].clone();
        assert_eq!(mounted(id, handle), [(super::super::host::effect_instance(number), name, frame, true)]);
        assert_eq!((at(id, 9., None, false).running.len(), mounted(id, handle).len()), (0, 0));
        assert!(crate::free(handle) && crate::free(id));
    }

    #[test]
    fn a_place_of_too_many_numbers_and_a_number_of_too_many_digits_are_refused() {
        let id = page();
        let seen = at(id, 1., Some("long"), false);
        assert_eq!(seen.running.len(), 1);
        assert_eq!((seen.running[0].2, seen.due, seen.running[0].3), (seat(id, "seat"), 4., false));
        assert_eq!(at(id, 1.1, None, false).counts[0], 1);
        for _ in 0..10 {
            at(id, 1.2, Some("grow"), false);
        }
        let sizes = {
            let handle = find::<PageHandle>(id).unwrap();
            let guard = handle.lock().unwrap();
            let s = guard.as_ref().unwrap().page.snapshot().unwrap();
            let values = s.session.values();
            match (s.session.state()[2], s.session.state()[3]) {
                (Value::List(range), Value::String(text)) => (values.list(range).unwrap().len(), values.string(text).unwrap().len()),
                _ => (0, 0),
            }
        };
        assert_eq!(sizes, (5 << 10, 65 << 10));
        let seen = at(id, 5., Some("long"), false);
        assert_eq!(seen.running.len(), 1);
        assert_eq!((seen.running[0].2, seen.due, seen.running[0].3), (seat(id, "seat"), 8., false));
        assert_eq!(at(id, 5.1, None, false).counts[0], 3);
        assert!(crate::free(id));
    }

    #[test]
    fn options_take_a_number_as_text_or_a_flag_and_an_empty_place_is_nowhere() {
        let id = page();
        let seen = at(id, 1., Some("worded"), false);
        let [x, y, width, height] = seat(id, "seat");
        assert_eq!(seen.running.len(), 1);
        assert_eq!((seen.running[0].2, seen.due), ([x + width / 2. - 4., y + height / 2. - 4., 8., 8.], 2.));
        assert_eq!(at(id, 1.1, None, false).counts[0], 1);
        assert_eq!((at(id, 2., None, false).counts[0], effect_count()), (2, 0));
        assert!(crate::free(id));
    }

    #[test]
    fn a_document_number_that_is_not_finite_refuses_the_effect_and_a_huge_one_is_bounded() {
        use loom_runtime::page::effects::{MAX_DURATION, MAX_SIDE};
        let id = page();
        let seen = at(id, 1., Some("wild"), false);
        assert_eq!((seen.hosted.len(), seen.running.len(), seen.due, effect_count()), (0, 0, f64::INFINITY, 0));
        assert_eq!(at(id, 1.1, None, false).counts[0], 6);
        let seen = at(id, 2., Some("huge"), false);
        let [x, y, width, height] = seat(id, "seat");
        assert_eq!(seen.running.len(), 1);
        assert_eq!((seen.running[0].2, seen.due), ([x + width / 2. - MAX_SIDE / 2., y + height / 2. - MAX_SIDE / 2., MAX_SIDE, MAX_SIDE], 2. + MAX_DURATION));
        assert_eq!((at(id, 2. + MAX_DURATION, None, false).running.len(), effect_count()), (0, 0));
        assert!(crate::free(id));
    }

    #[test]
    fn a_frames_name_is_played_by_the_page_and_other_names_go_to_the_host() {
        let id = page();
        let seen = at(id, 1., Some("host"), false);
        assert_eq!(seen.hosted, ["effects.play", "effects.fly"]);
        let [x, y, width, _] = seat(id, "seat");
        assert_eq!(seen.running.len(), 1);
        let (number, name, frame, flies) = seen.running[0].clone();
        assert_eq!((name.as_str(), frame, flies, number >> 63, effect_count()), ("frames:a:once", seat(id, "seat"), false, 1, 1));
        assert_eq!((seen.moves, seen.due, seen.counts), (false, 4., [0, 0]));
        let seen = at(id, 2., Some("play"), false);
        assert!(seen.hosted.is_empty());
        assert_eq!(seen.running[1].2, [x + width / 2. - 4., y - 4., 8., 8.]);
        assert_eq!((seen.due, effect_count()), (4., 2));
        let seen = at(id, 3.9, None, false);
        assert_eq!((seen.running.len(), seen.counts), (2, [0, 0]));
        let seen = at(id, 4., None, false);
        assert_eq!((seen.running.len(), seen.counts, effect_count(), seen.due), (0, [1, 0], 0, f64::INFINITY));
        assert_eq!(at(id, 9., None, false).counts, [1, 0]);
        assert!(crate::free(id));
    }

    #[test]
    fn a_played_effect_ends_with_its_last_frame_and_a_flight_only_with_its_path() {
        let id = page();
        let played = at(id, 1., Some("play"), false).running[0].0;
        let seen = at(id, 1., Some("fly"), false);
        let (flight, _, frame, flies) = seen.running[1].clone();
        let start = seat(id, "start");
        assert_eq!((flies, seen.moves, [frame[0] + frame[2] / 2., frame[1] + frame[3] / 2.]), (true, true, [start[0] + start[2] / 2., start[1] + start[3] / 2.]));
        assert!(!noted(id, played, 0) && !noted(id, flight, ENDED) && noted(id, played, ENDED));
        assert_eq!(effect_count(), 1);
        let seen = at(id, 1.5, None, false);
        assert_eq!((seen.running.len(), seen.counts[0], seen.running[0].2[2] > frame[2]), (1, 1, true));
        let seen = at(id, 2., None, false);
        assert_eq!((seen.running.len(), seen.counts[0], effect_count(), seen.moves), (0, 2, 0, false));
        let rect = at(id, 3., Some("rect"), false);
        assert_eq!((rect.running.len(), rect.due), (1, 3.2));
        assert!(noted(id, rect.running[0].0, FAILED) && noted(id, rect.running[0].0, 0));
        assert_eq!((at(id, 3.1, None, false).counts[0], effect_count()), (3, 0));
        let still = at(id, 4., Some("fly"), true);
        assert_eq!((still.running.len(), still.hosted.len(), still.moves), (0, 0, true));
        assert_eq!(at(id, 4.1, None, true).counts[0], 4);
        assert!(crate::free(id));
    }

    #[test]
    fn an_effect_without_a_place_a_size_or_a_free_seat_draws_nothing_and_still_calls_then() {
        let id = page();
        let seen = at(id, 1., Some("lost"), false);
        assert_eq!((seen.hosted.len(), seen.running.len(), seen.counts[0], seen.moves, effect_count()), (0, 1, 0, true, 1));
        assert_eq!(at(id, 1.1, None, false).counts, [4, 0]);
        assert_eq!((at(id, 4., None, false).running.len(), effect_count()), (0, 0));
        assert_eq!(at(id, 4.1, None, false).counts, [4, 0]);
        let seen = at(id, 5., Some("many"), false);
        assert_eq!((seen.hosted.len(), seen.running.len(), effect_count()), (0, 64, 64));
        assert_eq!(at(id, 5.1, None, false).counts, [4, 2]);
        assert!(crate::free(id));
        assert_eq!(effect_count(), 0);
    }

    #[test]
    fn a_bare_frames_key_is_refused_by_the_frame_store_and_then_still_runs() {
        let id = page();
        let seen = at(id, 1., Some("bare"), false);
        assert_eq!((seen.hosted.len(), seen.running.len()), (0, 1));
        let number = seen.running[0].0;
        let reel = crate::reels::show(number, "frames:a", 8, 8, true, false, &mut [0; 16]);
        assert!(reel.flags & FAILED != 0 && noted(id, number, reel.flags));
        assert_eq!((at(id, 1.1, None, false).counts[0], effect_count()), (1, 0));
        assert!(crate::free(id));
    }

    #[test]
    fn a_step_that_asks_for_far_more_effects_than_the_limit_begins_the_limit_and_keeps_twice_as_many_calls() {
        let id = page();
        let seen = at(id, 1., Some("flood"), false);
        assert_eq!((seen.hosted.len(), seen.running.len(), effect_count()), (0, 64, 64));
        assert_eq!(at(id, 1.1, None, false).counts, [0, 64]);
        assert_eq!((at(id, 1.2, Some("flood"), false).running.len(), at(id, 1.3, None, false).counts), (64, [0, 192]));
        assert!(crate::free(id));
        assert_eq!(effect_count(), 0);
    }

    #[test]
    fn a_page_dropped_after_a_fault_ends_every_effect_it_began() {
        let id = page();
        assert_eq!((at(id, 1., Some("play"), false).running.len(), effect_count()), (1, 1));
        let handle = find::<PageHandle>(id).unwrap();
        let faulted = handle.lock().unwrap().as_mut().unwrap().page.with_session(|_| -> loom_runtime::values::Result<()> { std::panic::resume_unwind(Box::new(())) });
        assert!(faulted.is_err() && handle.lock().unwrap().as_ref().unwrap().page.snapshot().is_err());
        drop(handle);
        assert!(crate::free(id));
        assert_eq!(effect_count(), 0);
    }
}
