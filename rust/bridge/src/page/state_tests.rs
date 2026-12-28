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

type Turn = (usize, Vec<Vec<u8>>, bool);

fn frames(is_sent: bool, turns: &[Turn]) -> Vec<String> {
    let source = "state on = false
        state far = 0
        on timed() { withAnimation(0.4) { on = !on } }
        on brief() { withAnimation(0.2) { far += 30 } }
        on plain() { far += 30 }
        ZStack { Rect().fill(\"#ff0000\").frame(width: 40, height: 40).offset(x: on ? 90 : far).opacity(on ? 1 : 0.2)
        if on { Rect().fill(\"#ff0000\").frame(width: 20, height: 20).transition(\"|fade\") } }";
    let page = motion_tests::test_page(source);
    let spring = [int(11), num(0.3), num(0.), text("spring"), list(&[num(1.), num(150.), num(12.), num(0.3)])];
    let frames = (0..16)
        .map(|frame| {
            let now = 1. + frame as f64 * 0.05;
            let turns = turns.iter().filter(|turn| turn.0 == frame);
            let surface = list(&[int(420), int(1360), num(now), int(1), int(2), int(0), int(1), int(1)]);
            if is_sent {
                for (_, event, is_sprung) in turns {
                    let event = [&event[..], if *is_sprung { &spring } else { &[] }].concat();
                    ask(page, &[text("send"), num(now), list(&event)]).unwrap();
                }
                ask(page, &[text("render"), surface, list(&[])]).unwrap();
            } else {
                let events: Vec<_> = turns
                    .flat_map(|(_, event, is_sprung)| is_sprung.then(|| list(&spring)).into_iter().chain([list(event)]))
                    .collect();
                let packet = [b"LPI1".to_vec(), list(&[surface, list(&[]), list(&events), list(&[])])].concat();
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
}

fn turn(frame: usize, name: &str) -> Turn {
    (frame, vec![int(1), text(name), list(&[])], false)
}

#[test]
fn a_timed_change_keeps_its_time_until_the_page_is_drawn() {
    let (timed, brief, plain) = (turn(1, "timed"), turn(1, "brief"), turn(1, "plain"));
    for turns in [vec![timed.clone()], vec![timed.clone(), turn(4, "timed")], vec![brief, timed.clone()], vec![plain.clone(), timed.clone()]] {
        let shown = frames(true, &turns);
        assert!(shown == frames(false, &turns), "{turns:?}");
        assert!(shown[2] != shown[4]);
    }
    let shown = frames(true, std::slice::from_ref(&plain));
    assert!(shown == frames(false, std::slice::from_ref(&plain)) && shown[2] == shown[4]);
    assert!(frames(true, &[timed.clone(), plain.clone()]) == frames(true, &[plain, timed]));
}

#[test]
fn a_change_from_the_host_brings_its_time_and_curve_to_a_page_that_holds_its_state() {
    let set = vec![int(0), int(1), int(60)];
    let sprung = |event: &[Vec<u8>]| (1, event.to_vec(), true);
    let plain = frames(true, &[(1, set.clone(), false)]);
    for turns in [vec![sprung(&set)], vec![sprung(&turn(1, "plain").1)], vec![sprung(&turn(1, "timed").1)], vec![sprung(&set), (4, vec![int(0), int(1), int(0)], true)]] {
        let shown = frames(true, &turns);
        assert!(shown == frames(false, &turns), "{turns:?}");
        assert!(shown[2] != shown[4] && shown != plain);
    }
    assert!(plain[2] == plain[4]);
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
