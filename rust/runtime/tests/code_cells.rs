#![forbid(unsafe_code)]
use loom_runtime::{
    access::{AccessHost, Allowed, CodeCell, CodeCells, Role, allowed, code_cells},
    controls::{
        actions::Tap,
        batch::{Input as Touch, TimedInput},
        field::TextEdit,
        field_display::FieldUpdate,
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

const CODE: u32 = 0;
const OFF: u32 = 3;
const BUSY: u32 = 4;

struct Host;

impl AccessHost for Host {}
impl TextHost for Host {
    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer {
            size: Size { width: item.text.len() as f64 * 7., height: 16. },
            reusable: true,
        }
    }

    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

fn surface() -> Surface {
    Surface { viewport: Size { width: 320., height: 480. }, accessibility: true, ..Surface::default() }
}

fn open(names: &[(&str, &str)]) -> Page<'static> {
    let hex = include_str!("fixtures/code-cells.txt").trim();
    let data: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let names = Translations::new(names.iter().copied()).unwrap();
    let environment = Environment::default().with_translations(Arc::new(names));
    Page::open_owned_with_environment(&data, Trust::App, &[], &[], environment, surface(), &mut Host).unwrap()
}

fn cells(page: &Page<'_>, row: usize) -> CodeCells {
    let view = page.snapshot().unwrap();
    code_cells(view.session, view.layout, &view.access[row]).unwrap()
}

fn told(page: &Page<'_>, row: usize) -> Vec<(String, Option<u8>, bool)> {
    cells(page, row).items.into_iter().map(|cell| (cell.label, cell.value, cell.is_focused)).collect()
}

fn set(page: &mut Page<'_>, slot: u32, value: Input<'_>) {
    page.step(&[Event::Set(SlotId(slot), value)], &[], surface(), &mut Host).unwrap();
}

fn edit(page: &mut Page<'_>, text: &str, caret: usize) {
    let view = page.snapshot().unwrap();
    let instance = view.access[0].instance;
    let identity = view.session.instances()[instance as usize].identity;
    let mut edit = TextEdit::new(text, 0, false);
    edit.select(caret, caret);
    let field = FieldUpdate { identity, edit: &edit, key_window: true };
    let inputs = [Touch::Focus(Some(instance)), Touch::Field(field)].map(|event| TimedInput { time: 0., event });
    page.step_inputs(&[], &inputs, surface(), &mut Host, |_, _, _| Tap::default()).unwrap();
}

#[test]
fn a_code_field_is_told_with_its_code_and_each_of_its_cells() {
    let page = open(&[]);
    let view = page.snapshot().unwrap();
    let rows: Vec<_> = view.access.iter().map(|n| (n.role, n.label.as_str(), n.value.as_deref(), n.help.as_str())).collect();
    assert_eq!(rows, [
        (Role::CodeField, "Login code", Some("12"), "From the message"),
        (Role::CodeField, "", None, ""),
        (Role::CodeField, "", Some("98"), ""),
        (Role::StaticText, "plain", None, ""),
    ]);
    assert_eq!(allowed(view.session, &view.access[0]).unwrap(), Allowed::REVEAL);
    assert_eq!(cells(&page, 3), CodeCells::default());
    let code = cells(&page, 0);
    assert_eq!(code.allowed, Allowed(Allowed::FOCUS.0 | Allowed::REVEAL.0));
    let expected = [(1, Some(1), 58.), (2, Some(2), 106.), (3, None, 154.), (4, None, 202.)].map(|(index, value, x)| CodeCell {
        label: format!("Digit {index} of 4"),
        value,
        is_focused: false,
        frame: Frame { x, y: 11., width: 40., height: 40. },
    });
    assert_eq!(code.items, expected);
    let places = |row| cells(&page, row).items.iter().map(|cell| (cell.frame.x, cell.frame.y)).collect::<Vec<_>>();
    assert_eq!(places(1), [(-40., 0.), (8., 0.), (56., 0.), (104., 0.), (152., 0.), (200., 0.)]);
    assert_eq!(places(2), [(10., 0.), (58., 0.), (106., 0.), (154., 0.), (202., 0.)]);
}

#[test]
fn cells_have_the_translated_name() {
    let page = open(&[("VoiceOver.Common.DigitOf", "Ziffer %2$d/%1$d")]);
    let names: Vec<_> = cells(&page, 0).items.into_iter().map(|cell| cell.label).collect();
    assert_eq!(names, ["Ziffer 4/1", "Ziffer 4/2", "Ziffer 4/3", "Ziffer 4/4"]);
    let page = open(&[("VoiceOver.Common.DigitOf", "VoiceOver.Common.DigitOf")]);
    assert_eq!(cells(&page, 0).items[0].label, "Digit 1 of 4");
}

#[test]
fn the_edited_cell_is_the_focused_one_and_the_row_is_not() {
    let mut page = open(&[]);
    for (text, caret, focused) in [("12", 2, 2), ("12", 0, 0), ("1234", 4, 3), ("1234", 3, 3)] {
        edit(&mut page, text, caret);
        let found: Vec<_> = told(&page, 0).iter().map(|cell| cell.2).collect();
        assert_eq!(found, [0, 1, 2, 3].map(|index| index == focused), "{text} {caret}");
        let view = page.snapshot().unwrap();
        assert_eq!(view.access[0].value.as_deref(), Some(text));
        assert!(view.access.iter().all(|node| !node.focused));
        assert!(told(&page, 2).iter().all(|cell| !cell.2));
    }
}

#[test]
fn a_disabled_or_busy_code_field_takes_no_focus_and_no_actions() {
    let mut page = open(&[]);
    set(&mut page, CODE, Input::Text("7"));
    assert_eq!(told(&page, 0)[..2], [("Digit 1 of 4".to_owned(), Some(7), false), ("Digit 2 of 4".to_owned(), None, false)]);
    set(&mut page, OFF, Input::Bool(true));
    set(&mut page, BUSY, Input::Bool(true));
    let view = page.snapshot().unwrap();
    assert_eq!([0, 1, 2].map(|row| view.access[row].enabled), [false, false, true]);
    assert_eq!([0, 1].map(|row| cells(&page, row).allowed), [Allowed::REVEAL, Allowed::default()]);
    let revision = view.revision;
    for action in [AccessAction::Press, AccessAction::Increment, AccessAction::Named(0), AccessAction::MoveForward] {
        for row in 0..3 {
            assert!(!page.accessibility_action(revision, row, action, Tap::default(), &mut Host).unwrap());
        }
    }
}
