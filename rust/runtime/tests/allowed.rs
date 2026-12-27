#![forbid(unsafe_code)]
use loom_runtime::{
    access::{AccessHost, Allowed, allowed},
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    },
    model::{SlotId, Trust},
    page::{Page, Surface},
    session::{Event, Input},
};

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
    Surface {
        viewport: Size { width: 320., height: 480. },
        accessibility: true,
        ..Surface::default()
    }
}

fn offers(page: &Page<'_>) -> Vec<(String, u32)> {
    let view = page.snapshot().unwrap();
    let offered = view.access.iter().map(|node| (node.label.clone(), allowed(view.session, node).unwrap().0));
    offered.collect()
}

#[test]
fn each_view_tells_what_can_be_done_with_it() {
    let hex = include_str!("fixtures/allowed.txt").trim();
    let data: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface(), &mut Host).unwrap();
    let (reveal, press, menu) = (Allowed::REVEAL.0, Allowed::PRESS.0, Allowed::MENU.0);
    let (adjust, edit, focus) = (Allowed::ADJUST.0, Allowed::EDIT.0, Allowed::FOCUS.0);
    let named = |rows: &[(&str, u32)]| rows.iter().map(|&(name, bits)| (name.to_owned(), bits)).collect::<Vec<_>>();
    assert_eq!(offers(&page), named(&[
        ("plain", reveal),
        ("tapped", reveal | press),
        ("held", reveal | press),
        ("adjusted", reveal | adjust),
        ("linked", reveal | press),
        ("inside", reveal | menu),
        ("toggle", reveal | press),
        ("shown", reveal),
        ("slider", reveal | press | adjust | edit),
        ("field", reveal | focus | edit),
        ("secure", reveal | focus),
        ("search", reveal | press | focus | edit),
        ("waiting", reveal | press),
    ]));
    let set = |page: &mut Page<'_>, slot, on| {
        page.step(&[Event::Set(SlotId(slot), Input::Bool(on))], &[], surface(), &mut Host).unwrap();
    };
    set(&mut page, 0, true);
    set(&mut page, 1, true);
    assert_eq!(offers(&page), named(&[
        ("plain", reveal),
        ("tapped", reveal | press),
        ("held", reveal | press),
        ("adjusted", reveal),
        ("linked", reveal),
        ("inside", reveal),
        ("toggle", reveal),
        ("shown", reveal),
        ("slider", reveal),
        ("field", reveal),
        ("secure", reveal | focus),
        ("search", reveal),
        ("waiting", 0),
    ]));
}
