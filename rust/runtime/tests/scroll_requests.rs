#![forbid(unsafe_code)]
use loom_runtime::binary::DecodeProfile;
use loom_runtime::display::{Display, Grid};
use loom_runtime::document::decode;
use loom_runtime::layout::box_model::Size;
use loom_runtime::layout::engine::TextAnswer;
use loom_runtime::layout::flights::Moment;
use loom_runtime::layout::page::{PageLayout, TextHost, TextItem};
use loom_runtime::layout::request::{Aim, Anchor, ScrollRequest};
use loom_runtime::layout::tree::Kind;
use loom_runtime::model::Trust;
use loom_runtime::session::{Event, Input, Session};

const SWIFT: &str = include_str!("fixtures/scroll-requests.txt");
const JUMPS_FROM_THE_SHOWN_ROWS: &str = include_str!("fixtures/scroll-jumps.txt");
const VIEWPORT: Size = Size {
    width: 300.0,
    height: 400.0,
};

struct Cells;

impl TextHost for Cells {
    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer { size: Size { width: 8.0, height: 16.0 }, reusable: true }
    }

    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

fn bytes(hex: &str) -> Vec<u8> {
    let digits = (0..hex.len()).step_by(2);
    digits.map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
}

fn aim(words: &[&str]) -> Aim {
    let number = || words[words.len() - 1].parse().unwrap();
    match words[0] {
        "anchor" => Aim::Anchor(Anchor::named(words[1]), number()),
        "reveal" => Aim::Reveal(number()),
        "offset" => Aim::Offset(number()),
        "by" => Aim::By(number()),
        other => panic!("{other}"),
    }
}

struct Replay<'a> {
    page: PageLayout,
    session: Session<'a>,
    turns: usize,
}

impl Replay<'_> {
    fn scrolls(&self) -> Vec<u32> {
        let elements = (0..self.session.instances().len()).filter_map(|i| self.page.element(i));
        let scrolls =
            |&e: &u32| matches!(self.page.layout.n(e).kind, Kind::Scroll | Kind::HScroll);
        elements.filter(scrolls).collect()
    }

    fn act(&mut self, step: &str) {
        let words: Vec<_> = step.split(' ').collect();
        match words[0] {
            "ask" => self.page.scroll_to(ScrollRequest {
                id: words[1].to_owned(),
                aim: aim(&words[3..]),
                animated: words[2] == "true",
            }),
            "glide" => {
                let id = words[1].to_owned();
                let scrolls = self.scrolls();
                let scroll = scrolls.into_iter().find(|&e| self.page.id(&self.session, e) == id);
                let request = ScrollRequest { id, aim: aim(&words[2..]), animated: true };
                self.page.glide(scroll.unwrap(), request);
            }
            "wheel" => {
                let index: usize = words[1].parse().unwrap();
                let mut scrolls = self.scrolls();
                scrolls.retain(|&e| !self.page.layout.is_pager(e));
                self.page.cancel_scroll(scrolls[index]);
                self.page.scroll_by(scrolls[index], words[2].parse().unwrap());
            }
            "do" => {
                let args = words[2..].iter().map(|w| Input::Int(w.parse().unwrap()));
                let args: Vec<_> = args.collect();
                self.session.step(&[Event::Handler(words[1], &args)]).unwrap();
            }
            other => panic!("{other}"),
        }
    }

    fn frame(&mut self, now: f64) -> String {
        self.session.show(&mut self.page, &mut Cells, VIEWPORT).unwrap();
        let moment = Moment { now, reduces_motion: false };
        let session = &mut self.session;
        let moved = self.page.move_scrolls(session, &mut Cells, VIEWPORT, moment).unwrap();
        self.turns += moved.turns.len();
        self.page.display(VIEWPORT, Grid::default(), &mut Display::default());
        let places = self.scrolls().into_iter().map(|e| {
            let (tree, offset) = (&self.page.layout, self.page.layout.offset(e));
            let across = tree.n(e).kind == Kind::HScroll;
            format!("{:?}", if across { offset.x } else { offset.y })
        });
        let places: Vec<_> = places.collect();
        let lists = self.session.instances().iter();
        let lists = lists.filter_map(|i| self.session.lazy_rows(i.identity).map(|l| (i, l.1)));
        let rows: usize = lists
            .map(|(i, range)| {
                range.len() + self.session.retained_rows(i.identity).unwrap_or_default().len()
            })
            .sum();
        format!("{} {} {rows} {}", moved.moves_on, places.join(","), self.turns)
    }
}

fn differences(recorded: &str, stops: bool) -> (usize, usize, usize) {
    let (mut steps, mut wrong, mut jumped) = (0, 0, 0);
    let jumps = JUMPS_FROM_THE_SHOWN_ROWS.lines();
    let jumps: Vec<_> = jumps.map(|line| line.split_once(" or from the shown rows ").unwrap()).collect();
    for recorded in recorded.split("page 4c4f").skip(1) {
        let mut lines = recorded.lines();
        let page = bytes(&format!("4c4f{}", lines.next().unwrap()));
        let mut replay = None;
        let mut lost = false;
        for line in lines {
            if let Some(mirrored) = line.strip_prefix("open ") {
                let document = decode(&page, DecodeProfile::Bundled).unwrap();
                let mut session = Session::open(document, Trust::App).unwrap();
                let mut page = PageLayout::default();
                page.row_keep = Some(4.0);
                page.layout.scale = 2.0;
                page.layout.right_to_left = mirrored == "true";
                session.show(&mut page, &mut Cells, VIEWPORT).unwrap();
                replay = Some(Replay { page, session, turns: 0 });
                lost = false;
                continue;
            }
            if lost {
                continue;
            }
            let replay = replay.as_mut().unwrap();
            let (step, swift) = line.split_once(" = ").unwrap();
            let jump = jumps.iter().find(|(jump, _)| *jump == line);
            jumped += usize::from(jump.is_some());
            let expected = jump.map_or(swift, |(_, answer)| answer);
            let (acts, time) = step.rsplit_once(';').unwrap_or(("", step));
            acts.split(';').filter(|a| !a.is_empty()).for_each(|a| replay.act(a));
            let answer = replay.frame(time.parse().unwrap());
            steps += 1;
            if answer != expected {
                assert!(!stops, "step {steps}: {step}\n rust  {answer}\n expected {expected}");
                println!("step {steps}: {step}\n rust  {answer}\n expected {expected}");
                wrong += 1;
                lost = true;
            }
        }
    }
    (steps, wrong, jumped)
}

#[test]
fn a_page_goes_where_swift_goes_for_the_same_requests() {
    let (steps, _, jumped) = differences(SWIFT, true);
    assert_eq!((steps, jumped), (810, 11));
}

#[test]
#[ignore = "takes a recording of the Swift reference"]
fn a_recording_is_the_same() {
    let path = std::env::var("LOOM_SCROLLS").unwrap();
    let (steps, wrong, _) = differences(&std::fs::read_to_string(path).unwrap(), false);
    println!("{steps} steps, {wrong} runs differ");
}
