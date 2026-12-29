use super::*;
use loom_runtime::display::{Op, Step};
use loom_runtime::model::Frame;

const HISTORY: &str = r##"
meta structuralAnimation = 0.2
meta table = ["suppressRowMotion": true, "padViewport": true, "keep": 1]
state rows = []
state extra = 0
func height(k) = k == 90 ? 28 : k == 99 ? 76 + extra : 48
ScrollView(anchor: .bottom) {
    List(spacing: 0) {
        for k in rows key k {
            ZStack(alignment: k == 101 ? .trailing : .leading) {
                Rect().fill("#3366cc").frame(width: k + 100, height: height(k))
            }.frame(height: height(k)).fillWidth().id("m\(k)")
        }.rowHeight(height(k))
    }
}.fillWidth().fillHeight()
on arrive(k) { withAnimation(0.2) { rows.append(k) } }
"##;

fn history(body: impl FnOnce(&mut LivePage)) {
    let id = motion_tests::test_page(HISTORY);
    let handle = find::<PageHandle>(id).unwrap();
    let mut guard = handle.lock().unwrap();
    let live = guard.as_mut().unwrap();
    let surface = Surface { viewport: Size { width: 340., height: 400. }, ..live.surface };
    perform(live, surface, &[], &[], Output::Advance).unwrap();
    body(live);
    assert!(crate::free(id));
}

fn replay(live: &mut LivePage, events: &[Event<'_>]) -> Vec<Vec<Frame>> {
    let start = live.surface.now + 1. / 60.;
    (0..=30).map(|tick| {
        let now = start + f64::from(tick) / 60.;
        let surface = Surface { now, ..live.surface };
        perform(live, surface, if tick == 0 { events } else { &[] }, &[], Output::Advance).unwrap();
        let scene = live.page.snapshot().unwrap().display.drawing().unwrap();
        scene.commands.iter().filter_map(|c| match c.step {
            Step::Fill { shell, .. } => Some(shell.frame),
            Step::Content(Op::Fill { frame, .. }) => Some(frame),
            _ => None,
        }).collect()
    }).collect()
}

fn steady(live: &mut LivePage, rows: std::ops::Range<i64>, extra: i64) {
    let last = rows.end - 1;
    let values: Vec<_> = rows.map(Input::Int).collect();
    let events = [Event::Set(SlotId(0), Input::List(&values)), Event::Set(SlotId(1), Input::Int(extra))];
    let frames = replay(live, &events);
    let end = &frames[30];
    assert_eq!(end.last().unwrap().width, (100 + last) as f64);
    for (tick, shown) in frames[..30].iter().enumerate() {
        assert_eq!(shown, end, "frame {tick}");
    }
}

#[test]
fn history_opens_in_place() {
    for start in [90, 97] {
        history(|live| {
            steady(live, start..100, 0);
            steady(live, start..100, 0);
            steady(live, start..100, 20);
            steady(live, start - 2..100, 20);
            live.page.set_host_insets(Some([0., 44.])).unwrap();
            steady(live, start - 2..100, 20);
            steady(live, 1..7, 0);
            steady(live, start..100, 0);
        });
    }
}

#[test]
fn history_arrivals_slide() {
    history(|live| {
        let rows: Vec<_> = (80..100).map(Input::Int).collect();
        replay(live, &[Event::Set(SlotId(0), Input::List(&rows))]);
        for k in [100, 101] {
            let frames = replay(live, &[Event::Handler("arrive", &[Input::Int(k)])]);
            let y = |i: usize| frames[i].iter().find(|f| f.width == (100 + k) as f64).unwrap().y;
            assert!(y(2) > y(6) && y(6) > y(30));
            assert_eq!(y(30), 352.);
            assert_eq!(frames[30].last().unwrap().x, if k == 100 { 0. } else { 139. });
        }
    });
}

#[test]
fn a_page_with_its_own_heading_keeps_rows_below_that_heading() {
    let id = motion_tests::test_page(r#"
        state page = 0
        state heading = 30
        Pager(selection: $page) {
            VStack(spacing: 0) {
                Rect().frame(height: heading)
                ScrollView { Rect().frame(width: 300, height: 800).id("rows") }.fillHeight()
            }
            ScrollView { Rect().frame(width: 300, height: 800) }
        }.frame(width: 300, height: 400)
    "#);
    let handle = find::<PageHandle>(id).unwrap();
    let mut guard = handle.lock().unwrap();
    let live = guard.as_mut().unwrap();
    live.page.set_host_insets(Some([50., 0.])).unwrap();
    for (heading, expected) in [(30, 30.), (0, 50.), (25, 25.)] {
        let surface = Surface { now: live.surface.now + 0.1, viewport: Size { width: 300., height: 400. }, ..live.surface };
        perform(live, surface, &[Event::Set(SlotId(1), Input::Int(heading))], &[], Output::Advance).unwrap();
        let rows = live.page.named_instance("rows").unwrap();
        assert_eq!(live.page.inspected_frame(rows).unwrap().y, expected);
    }
    assert!(crate::free(id));
}
