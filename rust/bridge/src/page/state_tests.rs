use super::{Output, host, motion_tests, open, open_hosted, requirements, step};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

const PAGE: &str = r#"
state rows = []
state name = "a"
VStack { for row in rows key row.id { Rect().frame(width: 5, height: 5) } }.id(name)
on more() { rows.append(["id": 7, "text": "made here"]) }
"#;

fn int(n: usize) -> Vec<u8> {
    [&[3][..], &n.to_le_bytes()].concat()
}

fn num(n: f64) -> Vec<u8> {
    [&[4][..], &n.to_le_bytes()].concat()
}

fn text(s: &str) -> Vec<u8> {
    [&[5][..], &(s.len() as u32).to_le_bytes(), s.as_bytes()].concat()
}

fn list(items: &[Vec<u8>]) -> Vec<u8> {
    [&[6][..], &(items.len() as u32).to_le_bytes(), &items.concat()].concat()
}

fn rows(count: usize) -> Vec<u8> {
    let key = |s: &str| text(s)[1..].to_vec();
    let row = |n| [vec![7, 2, 0, 0, 0], key("id"), int(n), key("text"), text("first")].concat();
    list(&(0..count).map(row).collect::<Vec<_>>())
}

fn ask(page: u64, args: &[Vec<u8>]) -> Option<Vec<u8>> {
    read(step(page, Some(&[b"LPS1LPI1".to_vec(), list(args)].concat()), Output::Advance))
}

fn read(answer: crate::LoomBridgeAnswer) -> Option<Vec<u8>> {
    let bytes = (answer.state == crate::DONE).then(|| crate::find::<Vec<u8>>(answer.id).unwrap().to_vec());
    crate::free(answer.id);
    bytes
}

struct Reads {
    page: u64,
    known: [usize; 2],
}

impl Reads {
    fn send(&self, event: &[Vec<u8>]) {
        ask(self.page, &[text("send"), int(1), list(event)]).unwrap();
    }

    fn sent(&mut self) -> [bool; 2] {
        let known = list(&self.known.map(int));
        let bytes = ask(self.page, &[text("changed"), int(0), known]).unwrap();
        let mut at = 0;
        let sent = [0, 1].map(|slot| {
            at += 1;
            if bytes[at - 1] == 0 {
                return false;
            }
            self.known[slot] = u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap()) as usize;
            let value = ask(self.page, &[text("read"), int(slot)]).unwrap();
            assert_eq!(bytes[at + 8..][..value.len()], value);
            at += 8 + value.len();
            true
        });
        assert_eq!(at, bytes.len());
        sent
    }
}

#[test]
fn a_value_is_copied_again_only_when_it_changed() {
    let page = motion_tests::test_page(PAGE);
    let mut reads = Reads { page, known: [0; 2] };
    reads.send(&[int(0), int(0), rows(500)]);
    assert_eq!(reads.sent(), [true; 2]);
    assert_eq!(reads.sent(), [false; 2]);
    reads.send(&[int(0), int(1), text("other")]);
    assert_eq!(reads.sent(), [false, true]);
    reads.send(&[int(7), int(0), vec![0], vec![0], list(&[list(&[int(5), int(0), int(2), list(&[])])])]);
    assert_eq!(reads.sent(), [true, false]);
    reads.send(&[int(9), int(0), list(&[])]);
    assert_eq!(reads.sent(), [true, false]);
    ask(page, &[text("suspend")]).unwrap();
    ask(page, &[text("resume")]).unwrap();
    assert_eq!(reads.sent(), [false; 2]);
    let one = ask(page, &[text("changed"), int(1), list(&[int(reads.known[1])])]);
    assert_eq!(one, Some(vec![0]));
    assert!(crate::free(page));
}

#[test]
fn an_expression_that_is_a_whole_list_answers_with_its_slot() {
    let page = motion_tests::test_page(PAGE);
    let reads = Reads { page, known: [0; 2] };
    reads.send(&[int(0), int(0), rows(200)]);
    let slots = (0..64).filter_map(|id| ask(page, &[text("evalShared"), int(id), list(&[])]));
    assert!(slots.filter(|answer| *answer == [11, 0, 0, 0, 0]).count() > 0);
    assert!(crate::free(page));
}

#[test]
fn a_timed_change_keeps_its_time_until_the_page_is_drawn() {
    let source = "state on = false
        state far = 0
        on timed() { withAnimation(0.4) { on = !on } }
        on brief() { withAnimation(0.2) { far += 30 } }
        on plain() { far += 30 }
        ZStack { Rect().fill(\"#ff0000\").frame(width: 40, height: 40).offset(x: on ? 90 : far).opacity(on ? 1 : 0.2)
        if on { Rect().fill(\"#ff0000\").frame(width: 20, height: 20).transition(\"|fade\") } }";
    let frames = |sent: bool, turns: &[(usize, &str)]| {
        let page = motion_tests::test_page(source);
        let frames: Vec<_> = (0..16)
            .map(|frame| {
                let now = 1. + frame as f64 * 0.05;
                let turns = turns.iter().filter(|turn| turn.0 == frame);
                let turns: Vec<_> = turns.map(|turn| list(&[int(1), text(turn.1), list(&[])])).collect();
                let surface = list(&[int(420), int(1360), num(now), int(1), int(2), int(0), int(1), int(1)]);
                if sent {
                    for turn in turns {
                        ask(page, &[text("send"), num(now), turn]).unwrap();
                    }
                    ask(page, &[text("render"), surface, list(&[])]).unwrap();
                } else {
                    let packet = [b"LPI1".to_vec(), list(&[surface, list(&[]), list(&turns), list(&[])])].concat();
                    let answer = step(page, Some(&packet), Output::Advance);
                    assert_eq!(answer.state, crate::DONE);
                    crate::free(answer.id);
                }
                crate::with_page_snapshot(page, |page| {
                    let scene = page.display.drawing().unwrap();
                    format!("{:?} {}", scene.commands, scene.exits.samples.len())
                })
                .unwrap()
            })
            .collect();
        assert!(crate::free(page));
        frames
    };
    for turns in [&[(1, "timed")][..], &[(1, "timed"), (4, "timed")], &[(1, "plain")], &[(1, "brief"), (1, "timed")], &[(1, "plain"), (1, "timed")]] {
        let shown = frames(true, turns);
        assert!(shown == frames(false, turns), "{turns:?}");
        assert_eq!(shown[2] != shown[4], turns != [(1, "plain")]);
    }
    assert!(frames(true, &[(1, "timed"), (1, "plain")]) == frames(true, &[(1, "plain"), (1, "timed")]));
}

const MEASURED: &str = r#"import text
state n = 0
VStack { for i in [1, 2, 3] { Rect().width(n).height(text.measure("a", 13)[1]) } }
"#;

fn commands(fields: &[Vec<u8>]) -> Vec<u8> {
    let surface = list(&[100, 80, 0, 1, 1, 0, 0, 0].map(int));
    [b"LPI1".to_vec(), list(&[&[surface, list(&[])], fields].concat())].concat()
}

fn heights(page: u64) -> Vec<f64> {
    let heights = super::with_page_snapshot(page, |s| {
        let heights = s.session.properties().iter().filter(|p| p.key == 11);
        heights.filter_map(|p| s.session.values().double(p.value)).collect()
    });
    heights.unwrap()
}

#[test]
fn a_corrected_library_reply_reaches_the_properties_that_kept_the_old_one() {
    let document = motion_tests::test_document(MEASURED);
    let nothing = || [list(&[]), list(&[])];
    let asked = read(requirements(Some(&document), 2, Some(&commands(&nothing())))).unwrap();
    assert_eq!(&asked[..8], b"LPQ1\x01\0\0\0");
    let reply = |height| {
        let size = list(&[7, height, 1].map(int));
        list(&[list(&[text("text.measure"), [&[6], &asked[24..]].concat(), size])])
    };
    let [bindings, slots] = nothing();
    let page = open(Some(&document), 2, Some(&commands(&[bindings, slots, reply(15)])));
    assert_eq!((page.state, heights(page.id)), (crate::DONE, vec![15.; 3]));
    let set = |n, reply: Option<Vec<u8>>| {
        let events = list(&[list(&[int(0), int(0), int(n)])]);
        let fields = [vec![events, list(&[])], reply.into_iter().collect()].concat();
        assert_eq!(step(page.id, Some(&commands(&fields)), Output::Advance).state, crate::DONE);
        heights(page.id)
    };
    assert_eq!(set(1, None), [15.; 3]);
    assert_eq!(set(2, Some(reply(20))), [20.; 3]);
    assert_eq!(set(3, None), [20.; 3]);
    assert!(crate::free(page.id));
}

#[test]
fn an_immediate_page_uses_raw_translations_for_the_first_layout() {
    extern "C" fn locale(_: u64, kind: u32, request: u64, _: usize) {
        if kind == host::TRANSLATION && host::with_fast_request(request, |key| key == b"ScheduleController.at") == Some(true) {
            host::answer(request, Some(b"at"));
        }
    }
    let document = motion_tests::test_document(r#"VStack { Rect().height(l10n("ScheduleController.at") == "at" ? 14 : 0).id("label") }"#);
    let config = commands(&[list(&[]), vec![7, 0, 0, 0, 0], vec![0], vec![1], text("rawInputs")]);
    let answer = open_hosted(Some(&document), 2, Some(&config), host::Asker::new(0, locale));
    assert_eq!(answer.state, crate::DONE);
    let frame = super::queries::query(answer.id, &[super::Input::Text("frame"), super::Input::Text("label")]).unwrap();
    assert_eq!(f64::from_le_bytes(frame[24..32].try_into().unwrap()), 14.);
    assert!(crate::free(answer.id));
}

#[test]
fn raw_inputs_use_locale_fields_for_numbers_dates_and_amounts() {
    extern "C" fn locale(_: u64, kind: u32, request: u64, _: usize) {
        if kind != host::LOCALE_FIELDS { return }
        let fields = host::with_fast_request(request, |bytes| match bytes {
            [55, ..] => vec![text("1 250")],
            [57, ..] => vec![text("Jan 01")],
            [81, ..] => [0, 1970, 1, 1, 1, 5, 0, 20, 50].map(int).to_vec(),
            [83, ..] => vec![text("h:mm a")],
            [84, ..] => vec![text("M/d/y")],
            [87, 0, 0, 0, 0] => vec![text(","), text(" ")],
            [102, 2, 0, 0, 0, 0, 0] => vec![text(",")],
            _ => vec![],
        });
        if let Some(fields) = fields {
            host::answer(request, Some(&[b"LPI1".to_vec(), list(&fields)].concat()));
        }
    }
    let document = motion_tests::test_document(r#"
        state n = 1250
        VStack {
            Rect().height(formatNumber(n) == "1 250" ? 10 : 0)
            Rect().height(formatDate(n, "MMMdd") == "Jan 01" ? 20 : 0)
            Rect().height(dateParts(n, "UTC").minute == 20 ? 12 : 0)
            Rect().height(uses12HourClock("en-US") ? 14 : 0)
            Rect().height(datePattern("yMd", "en-US") == "M/d/y" ? 16 : 0)
            Rect().height(formatUnits(n, 2) == "12,5" ? 30 : 0)
            Rect().height(formatCompactNumber(n) == "1,2K" ? 40 : 0)
        }
    "#);
    let config = commands(&[list(&[]), vec![7, 0, 0, 0, 0], vec![0], vec![2], text("rawInputs")]);
    let answer = open_hosted(Some(&document), 2, Some(&config), host::Asker::new(0, locale));
    assert_eq!(answer.state, crate::DONE);
    assert_eq!(heights(answer.id), [10., 20., 12., 14., 16., 30., 40.]);
    assert!(crate::free(answer.id));
}

#[test]
fn raw_durations_and_local_times_survive_a_theme_change_without_host_builtins() {
    extern "C" fn locale(_: u64, kind: u32, request: u64, _: usize) {
        if kind != host::LOCALE_FIELDS { return }
        let fields = host::with_fast_request(request, |bytes| match bytes {
            [60, 1, 0, 0, 0, ..] => vec![int(75), text("1 min, 15 sec")],
            [66, 2, 0, 0, 0, ..] => vec![text("1970-01-01T04:01:15+04:00")],
            [81, 2, 0, 0, 0, ..] => [14400, 1970, 1, 1, 1, 5, 4, 1, 15].map(int).to_vec(),
            [82, 3, 0, 0, 0, ..] => vec![text("4:01 AM")],
            _ => vec![],
        });
        if let Some(fields) = fields {
            host::answer(request, Some(&[b"LPI1".to_vec(), list(&fields)].concat()));
        }
    }
    let document = motion_tests::test_document(r#"
        state seconds = 75
        state lang = "en_US"
        VStack {
            Rect().height(formatDuration(seconds) == "1 min, 15 sec" ? 10 : 0)
            Rect().height(dateParts(seconds, "Asia/Dubai").hour == 4 ? 20 : 0)
            Rect().height(dateFormat(["seconds": seconds], "Asia/Dubai") == "1970-01-01T04:01:15+04:00" ? 50 : 0)
            Rect().height(shortTime(4, 1, lang) == "4:01 AM" ? 60 : 0)
        }
    "#);
    let config = commands(&[list(&[]), vec![7, 0, 0, 0, 0], vec![0], vec![2], text("rawInputs")]);
    let page = open_hosted(Some(&document), 2, Some(&config), host::Asker::new(0, locale));
    assert_eq!(page.state, crate::DONE);
    assert_eq!(heights(page.id), [10., 20., 50., 60.]);
    let mut night = motion_tests::packet(None, None);
    night[60] = 1;
    assert_ne!(step(page.id, Some(&night), Output::Host).state, crate::FAILED);
    assert_eq!(heights(page.id), [10., 20., 50., 60.]);
    assert!(crate::free(page.id));
}

#[test]
fn a_page_keeps_the_answers_of_the_app_until_the_app_refreshes_it() {
    static HEIGHT: AtomicUsize = AtomicUsize::new(15);
    extern "C" fn call(_: u64, kind: u32, request: u64, _: usize) {
        if kind == host::FUNCTION {
            let size = list(&[7, HEIGHT.load(Relaxed), 1].map(int));
            host::answer(request, Some(&[b"LPI1".to_vec(), size].concat()));
        }
    }
    let document = motion_tests::test_document(MEASURED);
    let config = commands(&[list(&[]), vec![7, 0, 0, 0, 0], vec![0]]);
    let answer = open_hosted(Some(&document), 2, Some(&config), host::Asker::new(0, call));
    let page = answer.id;
    assert_eq!((answer.state, heights(page)), (crate::DONE, vec![15.; 3]));
    let stepped = |event: Vec<u8>| {
        let events = commands(&[list(&[event]), list(&[])]);
        assert_eq!(step(page, Some(&events), Output::Advance).state, crate::DONE);
        heights(page)
    };
    HEIGHT.store(20, Relaxed);
    assert_eq!(stepped(list(&[int(0), int(0), int(1)])), [15.; 3]);
    assert_eq!(stepped(list(&[int(10)])), [20.; 3]);
    HEIGHT.store(25, Relaxed);
    ask(page, &[text("send"), int(1), list(&[int(0), int(0), int(2)])]).unwrap();
    assert_eq!(heights(page), [20.; 3]);
    ask(page, &[text("send"), int(1), list(&[int(10)])]).unwrap();
    assert_eq!(heights(page), [25.; 3]);
    HEIGHT.store(30, Relaxed);
    ask(page, &[text("theme"), vec![7, 0, 0, 0, 0], vec![0]]).unwrap();
    assert_eq!(heights(page), [30.; 3]);
    assert!(crate::free(page));
}

#[test]
fn host_row_duration_applies_to_one_render_after_the_change() {
    let source = r#"state tall = false
        on grow() { tall = true }
        on animated() { withAnimation(0.4) { tall = true } }
        on reset() { tall = false }
        ScrollView { List(spacing: 0) { for i in range(8) key i {
            Rect().fill(.red).frame(height: tall && i == 0 ? 80 : 40).fillWidth()
        } } }"#;
    let frames = |via_host: bool| {
        let page = motion_tests::test_page(source);
        let draw = |now: f64, action: &str, duration: Option<f64>| {
            let surface = list(&[int(180), int(160), num(now), int(1), int(2), int(16), vec![0], int(1)]);
            if !action.is_empty() {
                ask(page, &[text("send"), num(now), list(&[int(1), text(action), list(&[])])]).unwrap();
            }
            let mut request = vec![text("render"), surface, list(&[])];
            request.extend(duration.map(num));
            ask(page, &request).unwrap();
            crate::with_page_snapshot(page, |page| format!("{:?}", page.display.drawing().unwrap().commands)).unwrap()
        };
        let shown = [
            draw(1., "", None),
            draw(2., if via_host { "grow" } else { "animated" }, via_host.then_some(0.4)),
            draw(2.2, "", None),
            draw(2.5, "", None),
            draw(3., "reset", None),
        ];
        assert!(crate::free(page));
        shown
    };
    let rows = frames(true);
    assert!(rows == frames(false));
    assert!(rows[0] == rows[1] && rows[1] != rows[2] && rows[2] != rows[3]);
    assert!(rows[0] == rows[4]);
}

#[test]
fn a_press_carries_its_anchor_before_an_opening_action_removes_it() {
    extern "C" fn measure(_: u64, kind: u32, request: u64, _: usize) {
        if kind == host::TEXT {
            host::answer(request, Some(&[b"LPI1".to_vec(), list(&[int(30), int(18)])].concat()));
        }
    }
    let config = commands(&[list(&[]), vec![7, 0, 0, 0, 0], vec![0], vec![2], text("rawInputs")]);
    for (target, opens) in [
        ("Rect().onTap { open = true }", false),
        ("Rect().tapOnPress().onTap { open = true }", true),
        ("Rect().tapOnPress().disabled(true).onTap { open = true }", true),
        (r#"Button("Show") { open = true }.tapOnPress().disabled(true)"#, false),
        ("Rect().tapOnPress().busy(true).onTap { open = true }", false),
    ] {
        let document = motion_tests::test_document(&format!(r#"state open = false
        ZStack {{
            if !open {{
                {target}.frame(width: 100, height: 30).id("opener")
            }}
        }}"#));
        let answer = open_hosted(Some(&document), 2, Some(&config), host::Asker::new(0, measure));
        assert_eq!(answer.state, crate::DONE, "{target}");
        let id = answer.id;
        let surface = list(&[100, 80, 1, 1, 1, 0, 0, 0].map(int));
        ask(id, &[text("render"), surface, list(&[])]).expect(target);
        let handle = crate::find::<super::PageHandle>(id).unwrap();
        let (rect, identity) = {
            let mut guard = handle.lock().unwrap();
            let page = &mut guard.as_mut().unwrap().page;
            let at = page.named_instance("opener").expect(target);
            (page.control_frame(at).unwrap(), page.snapshot().unwrap().session.instances()[at as usize].identity.0)
        };
        let x = num(rect.x + rect.width / 2.);
        let y = num(rect.y + rect.height / 2.);
        let event = list(&[int(0), x.clone(), y.clone(), int(1)]);
        let result = ask(id, &[text("pointerDown"), event, x, y, int(0), num(3.), vec![2], int(3), int(0)]).expect(target);
        let size = u32::from_le_bytes(result[..4].try_into().unwrap()) as usize;
        let anchor = &result[4..4 + size];
        assert_eq!(!anchor.is_empty(), opens, "{target}");
        if opens {
            assert_eq!(&anchor[..8], &identity.to_le_bytes());
            assert_eq!(&anchor[44..52], &rect.width.to_le_bytes());
            assert_eq!(&anchor[52..60], &rect.height.to_le_bytes());
        }
        assert_eq!(handle.lock().unwrap().as_ref().unwrap().page.named_instance("opener").is_none(), opens, "{target}");
        assert!(crate::free(id));
    }
}

#[test]
fn a_press_on_a_spacer_row_draws_and_releases_the_wave_without_a_native_layer() {
    extern "C" fn call(_: u64, _: u32, _: u64, _: usize) {}
    let document = motion_tests::test_document(r##"
        VStack { HStack { Spacer() }.frame(height: 40).fillWidth().ripple("#3366ff").onTap { }.id("row") }
    "##);
    let config = commands(&[list(&[]), vec![7, 0, 0, 0, 0], vec![0], vec![2], text("rawInputs")]);
    let page = open_hosted(Some(&document), 2, Some(&config), host::Asker::new(0, call));
    assert_eq!(page.state, crate::DONE);
    let pointer = |route, now, event| {
        ask(page.id, &[text(route), event, int(50), int(40), int(0), num(now), vec![2], int(3), int(0)])
    };
    let draw = |now| {
        let surface = list(&[int(100), int(80), num(now), int(1), int(1), int(0), int(0), int(0)]);
        ask(page.id, &[text("render"), surface, list(&[])]).unwrap();
        crate::with_page_snapshot(page.id, |s| s.display.drawing().unwrap().commands.len()).unwrap()
    };
    let resting = draw(1.);
    let down = list(&[0, 50, 40, 1].map(int));
    assert!(pointer("pointer", 2., down.clone()).is_none());
    pointer("pointerWithRipples", 2., down).unwrap();
    assert!(draw(2.2) > resting);
    pointer("pointer", 2.3, list(&[int(1), int(50), int(40), vec![0], vec![1]])).unwrap();
    assert_eq!(draw(3.), resting);
    assert!(crate::free(page.id));
}

#[test]
fn a_list_is_edited_only_when_the_page_still_holds_the_sent_one() {
    let row = |n: usize| [vec![7, 2, 0, 0, 0], text("id")[1..].to_vec(), int(n), text("text")[1..].to_vec(), text("first")].concat();
    let page = motion_tests::test_page(PAGE);
    let turn = |event: &[Vec<u8>]| {
        let reply = ask(page, &[text("send"), int(1), list(event)]).unwrap();
        u64::from_le_bytes(reply[reply.len() - 8..].try_into().unwrap()) as usize
    };
    let edit = |known: usize, head: usize, tail: usize, items: &[Vec<u8>]| turn(&[int(12), int(0), int(known), int(head), int(tail), list(items)]);
    let held = || ask(page, &[text("read"), int(0)]).unwrap();
    let whole = || turn(&[int(12), int(0), vec![0], int(0), int(0), rows(20)]);
    let first = whole();
    assert!(first > 0);
    assert_eq!(whole(), 0);
    let second = edit(first, 18, 0, &[row(30), row(31), row(32)]);
    assert!(second > first);
    let expected = |ids: &[usize]| {
        let other = motion_tests::test_page(PAGE);
        ask(other, &[text("send"), int(1), list(&[int(0), int(0), list(&ids.iter().map(|&n| row(n)).collect::<Vec<_>>())])]).unwrap();
        let bytes = ask(other, &[text("read"), int(0)]).unwrap();
        assert!(crate::free(other));
        bytes
    };
    let ids: Vec<_> = (0..18).chain([30, 31, 32]).collect();
    assert_eq!(held(), expected(&ids));
    assert_eq!(edit(second, 21, 0, &[]), second);
    assert_eq!(edit(first, 0, 0, &[]), 0);
    assert_eq!(held(), expected(&ids));
    let third = edit(second, 1, 2, &[row(40)]);
    assert_eq!(held(), expected(&[0, 40, 31, 32]));
    ask(page, &[text("send"), int(1), list(&[int(1), text("more"), list(&[])])]).unwrap();
    let grown = held();
    assert_eq!(edit(third, 0, 0, &[]), 0);
    assert_eq!(held(), grown);
    assert!(crate::free(page));
}

struct PointerPage(u64);

impl PointerPage {
    fn open(source: &str) -> Self { Self::with_text(source, 0) }

    fn with_text(source: &str, hit: u64) -> Self {
        extern "C" fn measure(hit: u64, kind: u32, request: u64, _: usize) {
            let result = match kind {
                host::TEXT => list(&[int(80), int(24)]),
                host::TEXT_HIT => {
                    let link = if hit == 1 || hit == 2 { text("local") } else { vec![0] };
                    let action = if hit == 3 {
                        list(&[int(0), text("code"), int(9), text("crosshair"), int(1), int(2), int(15), int(10)])
                    } else { vec![0] };
                    list(&[vec![if hit == 2 { 2 } else { 1 }], link, action])
                }
                _ => return,
            };
            host::answer(request, Some(&[b"LPI1".to_vec(), result].concat()));
        }
        let config = commands(&[list(&[]), vec![7, 0, 0, 0, 0], vec![0], vec![2], text("rawInputs")]);
        let document = motion_tests::test_document(source);
        let page = open_hosted(Some(&document), 2, Some(&config), host::Asker::new(hit, measure));
        assert_eq!(page.state, crate::DONE, "{source}");
        let surface = list(&[100, 80, 1, 1, 1, 0, 0, 0].map(int));
        ask(page.id, &[text("render"), surface, list(&[])]).unwrap();
        Self(page.id)
    }

    fn send(&self, kind: usize, at: [f64; 2], extra: &[Vec<u8>]) -> Vec<u8> {
        let [x, y] = at.map(num);
        let command = if kind == 0 { "pointerDown" } else { "pointer" };
        let input = list(&[&[int(kind), x.clone(), y.clone()][..], extra].concat());
        ask(self.0, &[text(command), input, x, y, int(0), num(2.), vec![2], int(3), int(0)])
            .unwrap_or_else(|| panic!("no page answer for event {kind} at {at:?}"))
    }

    fn exercise(&self) {
        let at = self.center();
        let away = [at[0] + 20., at[1]];
        let up = [vec![0], vec![1]];
        self.send(0, at, &[int(1)]);
        self.send(6, away, &[int(3)]);
        for rotate in [false, true] {
            for phase in [1, 8] {
                self.send(16, away, &[vec![1 + rotate as u8], int(phase), num(0.25)]);
            }
        }
        self.send(1, away, &up);
        self.send(15, at, &[]);
        self.send(0, at, &[int(2)]);
        self.send(8, at, &[int(2)]);
        self.send(1, at, &up);
        self.send(3, at, &[int(0), num(-5.), int(0), int(0), vec![2], int(0), vec![1]]);
        self.send(2, at, &[vec![0], vec![1]]);
    }

    fn center(&self) -> [f64; 2] {
        let frame = {
            let handle = crate::find::<super::PageHandle>(self.0).unwrap();
            let mut guard = handle.lock().unwrap();
            let page = &mut guard.as_mut().unwrap().page;
            let at = page.named_instance("target").unwrap();
            page.control_frame(at).unwrap()
        };
        [frame.x + frame.width * 0.5, frame.y + frame.height * 0.5]
    }
}

impl Drop for PointerPage {
    fn drop(&mut self) { assert!(crate::free(self.0)); }
}

#[test]
fn page_pointer_owns_magnify_and_rotate_while_dragging() {
    for event in ["onMagnify", "onRotate"] {
        let page = PointerPage::open(&format!(r#"
            state ends = 0
            state menus = 0
            state doubles = 0
            Rect().frame(width: 80, height: 40).id("target")
                .onDrag {{ }}.{event} {{ if ended {{ ends += 1 }} }}
                .onMenu {{ menus += 1 }}.onDoubleTap {{ doubles += 1 }}
        "#));
        page.exercise();
        for slot in 0..3 {
            assert_eq!(ask(page.0, &[text("read"), int(slot)]).unwrap(), int(1), "{event} slot {slot}");
        }
    }
}

#[test]
fn page_pointer_routes_rich_and_selectable_text() {
    for source in [
        r#"Text("[link](local)").markdown().onLink { }"#,
        r#"Text("||spoiler||").markdown(.rich)"#,
        r#"Text("selection").selectable()"#,
        r#"Text("action").onTextAction { }"#,
        r#"Text(spans: [["text": "emoji", "host": "body", "gen": 1]]).onTextAction { }"#,
    ] {
        let page = PointerPage::open(&format!(r#"{source}.frame(width: 80, height: 24).id("target")"#));
        page.exercise();
    }
}

#[test]
fn page_pointer_dispatches_only_the_hit_text_and_tracks_hover() {
    for (hit, cursor, expected) in [
        (1, "pointingHand", "local"),
        (2, "pointingHand", "revealspoiler"),
        (3, "crosshair", "tapcode"),
    ] {
        let page = PointerPage::with_text(r#"
            state selected = ""
            state taps = 0
            state detail = 0
            VStack {
                Text(spans: [["text": "hello", "host": "body", "gen": 1]])
                    .frame(width: 80, height: 24).id("target")
            }.onTextAction { selected = phase + id; detail = payload; emit("text-event", phase) }
             .onPress { emit("press-event", pressed) }
             .onTap { taps += 1 }.onLink { selected = url }
        "#, hit);
        let at = page.center();
        let hover = |p| page.send(2, p, &[vec![0], vec![1]]);
        let value = |slot| ask(page.0, &[text("read"), int(slot)]).unwrap();
        use loom_runtime::session::Input;
        let probe = |name| super::queries::query(page.0, &[Input::Text(name), Input::Double(at[0]), Input::Double(at[1])]);
        assert_eq!(probe("concealed").is_some(), hit == 2);
        assert_eq!(probe("inlineAction").is_some(), hit == 3);
        let menu = super::queries::query(page.0, &[Input::Text("pageMenu"), Input::Double(at[0]), Input::Double(at[1]), Input::Bool(false)]);
        assert_eq!(menu == Some(vec![3]), hit == 3);
        assert_eq!(value(0), text(""));
        let answer = hover(at);
        assert!(answer.windows(cursor.len()).any(|r| r == cursor.as_bytes()), "{hit} {answer:?}");
        if hit == 3 {
            assert!(answer.windows(10).any(|b| b == b"text-event"));
            assert_eq!(value(0), text("entercode"));
            hover([-1., -1.]);
            assert_eq!(value(0), text("exitcode"));
            page.send(15, at, &[]);
            assert_eq!(value(0), text("menucode"));
        }
        page.send(0, at, &[int(1)]);
        let release = page.send(1, at, &[vec![0], vec![1]]);
        assert!(release.windows(11).any(|b| b == b"press-event"));
        assert_eq!(value(0), text(expected));
        if hit == 3 { assert_eq!(value(2), int(9)); }
        assert_eq!(value(1), int(0));
    }
}

#[test]
fn page_pointer_checks_the_window_before_releasing() {
    let page = PointerPage::open(r#"
        state taps = 0
        Rect().frame(width: 80, height: 30).onTap { taps += 1 }.windowPointerPress().id("target")
    "#);
    let at = page.center();
    for (cancelled, taps) in [(true, 0), (false, 1)] {
        let reply = page.send(0, at, &[int(1)]);
        assert_ne!(reply[25] & 16, 0, "{reply:?}");
        page.send(1, at, &[vec![0], vec![1 + cancelled as u8]]);
        assert_eq!(ask(page.0, &[text("read"), int(0)]).unwrap(), int(taps));
    }
    page.exercise();
}
