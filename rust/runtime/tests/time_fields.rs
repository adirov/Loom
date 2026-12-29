#![forbid(unsafe_code)]
use loom_runtime::{
    access::{AccessHost, Allowed, Role, TimeFields, allowed, time_fields},
    controls::{
        actions::Tap,
        Point,
        batch::{Input as Touch, TimedInput},
        characters::AsciiCharacters,
        input_keys::System,
        pickers::TimeValue,
        typing::{Outcome, Press, Report, Rows, Typed},
    },
    environment::{Environment, Translations},
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    },
    model::{Frame, SlotId, Trust},
    page::{AccessAction, Page, Surface},
    session::{Event, Input},
};
use std::sync::Arc;

const SHOWN: usize = 0;
const OFF: usize = 1;
const BUSY: usize = 2;

struct Host;

impl AccessHost for Host {}
impl TextHost for Host {
    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer {
            size: Size { width: item.text.len() as f64 * 7., height: 16. },
            reusable: true,
        }
    }

    fn line_size(&mut self, text: &str, _: f32, _: f32, _: Option<f64>) -> Option<Size> {
        Some(Size { width: if text == ":" { 4. } else { 16. }, height: 16. })
    }

    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

fn surface() -> Surface {
    Surface { viewport: Size { width: 320., height: 480. }, accessibility: true, ..Surface::default() }
}

fn open(names: &[(&str, &str)]) -> Page<'static> {
    let hex = include_str!("fixtures/time-fields.txt").lines().next().unwrap();
    let data: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let names = Translations::new(names.iter().copied()).unwrap();
    let environment = Environment::default().with_translations(Arc::new(names));
    Page::open_owned_with_environment(&data, Trust::App, &[], &[], environment, surface(), &mut Host).unwrap()
}

fn time(text: &str) -> TimeValue {
    let mut fields = text.split(' ').map(|n| n.parse().unwrap());
    TimeValue { hours: fields.next().unwrap(), minutes: fields.next().unwrap(), seconds: fields.next() }
}

fn show(page: &mut Page<'_>, time: TimeValue) {
    time.with_record(|time| page.step(&[Event::Set(SlotId(SHOWN as u32), time)], &[], surface(), &mut Host).map(|_| ())).unwrap();
}

fn shown(page: &Page<'_>) -> TimeValue {
    let session = page.snapshot().unwrap().session;
    TimeValue::read(session.values(), session.state()[SHOWN]).unwrap()
}

fn set(page: &mut Page<'_>, slot: usize, on: bool) {
    page.step(&[Event::Set(SlotId(slot as u32), Input::Bool(on))], &[], surface(), &mut Host).unwrap();
}

fn fields(page: &Page<'_>, row: usize) -> TimeFields {
    let view = page.snapshot().unwrap();
    time_fields(view.session, view.layout, &view.access[row]).unwrap()
}

fn act(page: &mut Page<'_>, row: u32, action: AccessAction) -> bool {
    let revision = page.snapshot().unwrap().revision;
    page.accessibility_action(revision, row, action, Tap::default(), &mut Host).unwrap()
}

#[test]
fn a_time_picker_is_told_with_its_time_and_each_of_its_fields() {
    let mut page = open(&[("VoiceOver.Common.Hours", "Stunden")]);
    let view = page.snapshot().unwrap();
    let rows: Vec<_> = view.access.iter().map(|n| (n.role, n.label.as_str(), n.value.as_deref(), n.help.as_str())).collect();
    assert_eq!(rows, [
        (Role::TimePicker, "Time", Some("09:05"), "When to start"),
        (Role::TimePicker, "Alarm", Some("09:05"), ""),
        (Role::TimePicker, "Time", Some("01:02:03"), ""),
        (Role::StaticText, "plain", None, ""),
    ]);
    assert_eq!(allowed(view.session, &view.access[0]).unwrap(), Allowed::REVEAL);
    assert_eq!(fields(&page, 3), TimeFields::default());
    let told = |row| {
        let items = fields(&page, row).items.into_iter();
        items.map(|field| (field.label, field.value, field.limit)).collect::<Vec<_>>()
    };
    let named = |name: &str, value, limit| (name.to_owned(), value, limit);
    assert_eq!(told(0), [named("Stunden", 9, 23), named("Minutes", 5, 59)]);
    assert_eq!(told(2), [named("Stunden", 1, 23), named("Minutes", 2, 59), named("Seconds", 3, 59)]);
    let places = |page: &Page<'_>, row| {
        let frames = page.time_frames(row, &mut Host).unwrap();
        assert!(frames.iter().all(|f| (f.y, f.width, f.height) == (5., 22., 20.)));
        frames.iter().map(|f| f.x).collect::<Vec<_>>()
    };
    assert_eq!(places(&page, 0), [57., 88.]);
    assert_eq!(places(&page, 1), [-23., 8.]);
    assert_eq!(places(&page, 2), [9., 40., 71.]);
    assert!(places(&page, 3).is_empty());
    show(&mut page, time("9 5 0"));
    assert_eq!(places(&page, 0), [28., 59., 90.]);
}

#[test]
fn fields_step_and_take_values_as_in_swift() {
    let mut page = open(&[]);
    let mut changes = 0;
    for line in include_str!("fixtures/time-fields.txt").lines().skip(1) {
        let [before, field, action, after] = line.split('|').collect::<Vec<_>>()[..] else { panic!("{line}") };
        let field = field.parse().unwrap();
        let action = match action {
            "up" => AccessAction::StepField(field, true),
            "down" => AccessAction::StepField(field, false),
            value => AccessAction::SetField(field, value.parse().unwrap()),
        };
        show(&mut page, time(before));
        let row = field % 2;
        assert_eq!(act(&mut page, row, action), !after.is_empty(), "{line}");
        assert_eq!(shown(&page), time(if after.is_empty() { before } else { after }), "{line}");
        changes += usize::from(!after.is_empty());
    }
    assert_eq!(changes, 47);
}

#[test]
fn the_edited_field_is_the_focused_one_and_stays_so_when_it_is_stepped() {
    let mut page = open(&[]);
    let focused = |page: &Page<'_>| {
        assert!(page.snapshot().unwrap().access.iter().all(|node| !node.focused));
        fields(page, 0).items.iter().map(|field| field.is_focused).collect::<Vec<_>>()
    };
    assert_eq!(focused(&page), [false, false]);
    let instance = page.snapshot().unwrap().access[0].instance;
    let focus = TimedInput { time: 0., event: Touch::Focus(Some(instance)) };
    page.step_inputs(&[], &[focus], surface(), &mut Host, |_, _, _| Tap::default()).unwrap();
    assert_eq!(focused(&page), [true, false]);
    assert!(act(&mut page, 0, AccessAction::StepField(1, true)));
    assert_eq!(focused(&page), [true, false]);
    assert_eq!(shown(&page), time("9 6"));
}

#[test]
fn a_click_digits_tab_and_arrows_edit_the_time_of_the_page() {
    let (left, right, escape) = (123, 124, 53);
    let mut page = open(&[]);
    let type_into = |page: &mut Page<'_>, input| {
        page.type_into(input, &AsciiCharacters, &Rows::default(), System::Linux, surface(), &mut Host).unwrap()
    };
    let click = |page: &mut Page<'_>, row: usize, part: Option<usize>| {
        let frames = page.time_frames(row as u32, &mut Host).unwrap();
        let instance = page.snapshot().unwrap().access[row].instance;
        let picker = page.control_frame(instance).unwrap();
        let part = part.map_or(Frame::default(), |part| frames[part]);
        let point = Point { x: picker.x + part.x + part.width / 2., y: picker.y + part.y + part.height / 2. };
        type_into(page, Typed::Focus(None, Some(Press { point, clicks: 1, extends: false })))
    };
    let key = |page: &mut Page<'_>, code| type_into(page, Typed::Key { code, letter: None, flags: 0 });
    let tab = |page: &mut Page<'_>, forward| {
        let tab = TimedInput { time: 0., event: Touch::Traverse { forward } };
        page.step_inputs(&[], &[tab], surface(), &mut Host, |_, _, _| Tap::default()).unwrap();
    };
    let part = |page: &Page<'_>, row| fields(page, row).items.iter().position(|field| field.is_focused);

    let idle = |page: &Page<'_>| {
        let view = page.snapshot().unwrap();
        assert_eq!(view.display.drawing().unwrap().next_wake(), None);
        assert!(!view.moves_on);
        assert_eq!(page.motion_schedule(), (false, f64::INFINITY));
    };
    idle(&page);
    assert_eq!(click(&mut page, 0, None), Outcome { left: true, ..Outcome::default() });
    assert!(!page.types_time());
    assert!(click(&mut page, 0, Some(1)).handled);
    assert!(page.types_time());
    idle(&page);
    assert_eq!(part(&page, 0), Some(1));
    let picker = page.snapshot().unwrap().access[0].instance as usize;
    let typed = type_into(&mut page, Typed::Text("3"));
    assert_eq!((typed.reports, shown(&page)), (vec![(picker, Report::Time(time("9 3")))], time("9 3")));
    assert_eq!(part(&page, 0), Some(1));
    type_into(&mut page, Typed::Text("7"));
    assert_eq!((shown(&page), part(&page, 0)), (time("9 37"), Some(0)));
    idle(&page);
    assert_eq!(type_into(&mut page, Typed::Text("x")), Outcome::default());
    assert_eq!(type_into(&mut page, Typed::Paste("12")), Outcome::default());
    type_into(&mut page, Typed::Text("2"));
    type_into(&mut page, Typed::Text("9"));
    assert_eq!((shown(&page), part(&page, 0)), (time("23 37"), Some(1)));
    for (code, now) in [(right, 0), (left, 1), (left, 0)] {
        assert!(key(&mut page, code).handled);
        assert_eq!(part(&page, 0), Some(now));
    }
    tab(&mut page, true);
    assert_eq!(part(&page, 0), Some(1));
    tab(&mut page, false);
    assert_eq!(part(&page, 0), Some(0));
    tab(&mut page, true);
    tab(&mut page, true);
    assert_eq!((part(&page, 0), part(&page, 1)), (None, Some(0)));
    assert!(key(&mut page, escape).left);
    idle(&page);
    assert!(!page.types_time());
    assert_eq!(type_into(&mut page, Typed::Text("4")), Outcome::default());
    let revision = page.snapshot().unwrap().revision;
    for now in [0.016, 1., 60.] {
        let frame = page.step(&[], &[], Surface { now, ..surface() }, &mut Host).unwrap();
        assert_eq!(frame.revision, revision);
    }
    set(&mut page, OFF, true);
    assert_eq!(click(&mut page, 0, Some(1)), Outcome { left: true, ..Outcome::default() });
    assert_eq!(shown(&page), time("23 37"));
}

#[test]
fn a_disabled_busy_or_unanswered_time_picker_keeps_its_time() {
    let mut page = open(&[]);
    let adjusts = Allowed(Allowed::FOCUS.0 | Allowed::ADJUST.0 | Allowed::EDIT.0 | Allowed::REVEAL.0);
    assert_eq!([0, 1, 2].map(|row| fields(&page, row).allowed), [adjusts; 3]);
    assert!(!act(&mut page, 2, AccessAction::StepField(0, true)));
    for action in [AccessAction::StepField(2, true), AccessAction::SetField(9, 1.), AccessAction::Press, AccessAction::Increment] {
        assert!(!act(&mut page, 0, action));
    }
    assert!(!act(&mut page, 3, AccessAction::StepField(0, true)));
    set(&mut page, OFF, true);
    set(&mut page, BUSY, true);
    assert_eq!([0, 1].map(|row| fields(&page, row).allowed), [Allowed::REVEAL, Allowed::default()]);
    for row in 0..2 {
        assert!(!page.snapshot().unwrap().access[row as usize].enabled);
        assert!(!act(&mut page, row, AccessAction::StepField(0, true)));
        assert!(!act(&mut page, row, AccessAction::SetField(0, 3.)));
    }
    assert_eq!(shown(&page), time("9 5"));
}
