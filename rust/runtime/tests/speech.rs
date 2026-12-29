#![forbid(unsafe_code)]
use loom_runtime::{
    access::{AccessHost, Announcements, BusySpeech, BusyWord},
    environment::{Environment, Translations},
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    },
    model::{SlotId, Trust},
    page::{AccessAction, Page, Surface},
    session::{Event, Input},
};
use std::sync::Arc;

const WAITING: u32 = 0;
const AWAY: u32 = 1;

struct Host;

impl AccessHost for Host {}
impl TextHost for Host {
    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer { size: Size::default(), reusable: true }
    }

    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

struct Reader {
    page: Page<'static>,
    surface: Surface,
    frame: u32,
}

impl Reader {
    fn open(row: usize, names: &[(&str, &str)]) -> Self {
        let hex = include_str!("fixtures/speech-pages.txt").lines().nth(row).unwrap();
        let data: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let names = Translations::new(names.iter().copied()).unwrap();
        let environment = Environment::default().with_translations(Arc::new(names));
        let surface = Surface { viewport: Size { width: 300., height: 300. }, accessibility: true, ..Surface::default() };
        let page = Page::open_owned_with_environment(&data, Trust::App, &[], &[], environment, surface, &mut Host).unwrap();
        Self { page, surface, frame: 0 }
    }

    fn set(&mut self, slot: u32, on: bool) {
        self.page.step(&[Event::Set(SlotId(slot), Input::Bool(on))], &[], self.surface, &mut Host).unwrap();
    }

    fn hears(&mut self, time: f64) -> (Vec<String>, Option<f64>) {
        self.hears_from(time, false)
    }

    fn hears_from(&mut self, time: f64, is_covered: bool) -> (Vec<String>, Option<f64>) {
        self.frame += 1;
        let speech = self.page.speech(self.frame, time, is_covered).unwrap();
        (speech.lines.into_iter().map(|(_, text)| text).collect(), speech.next)
    }
}

fn said(words: &[&str], next: Option<f64>) -> (Vec<String>, Option<f64>) {
    (words.iter().map(|word| word.to_string()).collect(), next)
}

fn moment(text: &str) -> Option<f64> {
    text.parse().ok()
}

#[test]
fn a_screen_reader_hears_the_same_words_at_the_same_time_as_from_swift() {
    let (mut busy, mut told) = (BusySpeech::default(), Announcements::default());
    for line in include_str!("fixtures/speech.txt").lines() {
        if line == "page" {
            (busy, told) = Default::default();
            continue;
        }
        let [time, frame, flags, added, word, wakes, lines, ends] = line.split('|').collect::<Vec<_>>()[..] else { panic!("{line}") };
        let [is_busy, is_covered, is_cleared] = flags.chars().map(|flag| flag == '1').collect::<Vec<_>>()[..] else { panic!("{line}") };
        let time = moment(time).unwrap();
        busy.follow(frame.parse().unwrap());
        busy.update(is_busy, is_covered, time);
        assert_eq!((busy.word().map_or("-", BusyWord::name), busy.next()), (word, moment(wakes)), "{line}");
        if is_cleared {
            told.clear();
        }
        added.split_terminator(';').for_each(|text| told.add(text));
        let heard: Vec<_> = told.lines_at(time).map(|(part, text)| format!("{}:{text}", u32::MAX - part)).collect();
        assert_eq!((heard.join(" ").as_str(), told.next()), (lines, moment(ends)), "{line}");
    }
}

#[test]
fn a_page_says_loading_once_and_done_once() {
    let mut reader = Reader::open(0, &[]);
    assert_eq!(reader.hears(1.), said(&[], None));
    reader.set(WAITING, true);
    assert_eq!(reader.hears(2.), said(&[], Some(2.25)));
    assert_eq!(reader.hears(2.1), said(&[], Some(2.25)));
    assert_eq!(reader.hears(2.25), said(&["Loading"], None));
    assert_eq!(reader.hears(9.), said(&["Loading"], None));
    reader.set(WAITING, false);
    assert_eq!(reader.hears(10.), said(&["Done"], Some(12.)));
    assert_eq!(reader.hears(11.9), said(&["Done"], Some(12.)));
    assert_eq!(reader.hears(12.), said(&[], None));
}

#[test]
fn a_short_wait_of_a_page_is_silent_and_the_next_one_is_timed_anew() {
    let mut reader = Reader::open(0, &[]);
    reader.set(WAITING, true);
    assert_eq!(reader.hears(1.), said(&[], Some(1.25)));
    reader.set(WAITING, false);
    assert_eq!(reader.hears(1.2), said(&[], None));
    reader.set(WAITING, true);
    assert_eq!(reader.hears(1.3), said(&[], Some(1.55)));
    assert_eq!(reader.hears(1.5), said(&[], Some(1.55)));
    assert_eq!(reader.hears(1.55), said(&["Loading"], None));
}

#[test]
fn nobody_hears_of_a_wait_that_is_hidden_covered_or_away() {
    let mut reader = Reader::open(0, &[]);
    reader.set(AWAY, true);
    reader.set(WAITING, true);
    assert_eq!([1., 2.].map(|time| reader.hears(time)), [said(&[], None), said(&[], None)]);
    reader.set(AWAY, false);
    assert_eq!([3., 4.].map(|time| reader.hears(time)), [said(&[], Some(3.25)), said(&["Loading"], None)]);
    reader.set(WAITING, false);
    assert_eq!(reader.hears_from(5., true), said(&[], None));
    reader.set(WAITING, true);
    assert_eq!([6., 7.].map(|time| reader.hears(time)), [said(&[], Some(6.25)), said(&["Loading"], None)]);
    reader.frame += 1;
    reader.set(WAITING, false);
    assert_eq!(reader.hears(8.), said(&[], None));
}

#[test]
fn a_page_says_the_words_of_the_app() {
    let mut reader = Reader::open(0, &[("VoiceOver.Common.Loading", "Lädt"), ("VoiceOver.Common.Done", "Fertig")]);
    reader.set(WAITING, true);
    assert_eq!([0., 1.].map(|time| reader.hears(time).0), [vec![], vec!["Lädt".to_owned()]]);
    reader.set(WAITING, false);
    assert_eq!(reader.hears(2.).0, ["Fertig"]);
}

#[test]
fn a_notice_of_the_app_is_told_beside_the_wait_of_its_page() {
    let mut reader = Reader::open(0, &[]);
    reader.set(WAITING, true);
    reader.hears(1.);
    reader.page.announce("Sent");
    let both = reader.page.speech(2, 1.5, false).unwrap();
    assert_eq!(both.lines, [(u32::MAX, "Loading".to_owned()), (u32::MAX - 1, "Sent".to_owned())]);
    assert_eq!(both.next, Some(3.5));
    let mut still = Reader::open(1, &[]);
    still.page.announce("Sent");
    assert_eq!([1., 3.].map(|time| still.hears(time)), [said(&["Sent"], Some(3.)), said(&[], None)]);
}

#[test]
fn nothing_is_timed_without_a_screen_reader() {
    let mut reader = Reader::open(0, &[]);
    reader.surface.accessibility = false;
    reader.set(WAITING, true);
    reader.page.announce("Sent");
    assert_eq!([0., 1., 2.].map(|time| reader.hears(time)), [said(&[], None), said(&[], None), said(&[], None)]);
    reader.surface.accessibility = true;
    reader.set(WAITING, true);
    assert_eq!(reader.hears(3.), said(&[], Some(3.25)));
}

#[test]
fn a_missing_accessibility_row_does_not_act() {
    let mut reader = Reader::open(0, &[]);
    assert!(!reader.page.act_on_told(Vec::new(), 0, AccessAction::Menu(None), 1., &mut Host).unwrap());
}
