use loom_runtime::{
    access::AccessHost,
    controls::{
        Point,
        edit_menu::{Correction, EditCommand, EditMenu, EditOffer, OfferedCommand},
        field::TextEdit,
    },
    environment::{Environment, Translations},
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    },
    model::{Frame, Trust},
    page::{Page, Surface},
};
use std::sync::Arc;

struct Host;

impl AccessHost for Host {}
impl TextHost for Host {
    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer { size: Size { width: item.text.len() as f64 * 7., height: 16. }, reusable: true }
    }

    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

fn numbers(text: &str) -> Vec<f64> {
    text.split(' ').map(|number| number.parse().unwrap()).collect()
}

fn frame(text: &str) -> Frame {
    let [x, y, width, height] = numbers(text)[..] else { panic!("{text}") };
    Frame { x, y, width, height }
}

#[test]
fn the_menu_of_a_field_is_the_one_of_swift() {
    let recording = include_str!("fixtures/edit-menu.txt");
    let localized = |key: &str| Some(if key == "uRl-iY-unG.title" { "Ausschneiden" } else { key }.to_owned());
    for line in recording.lines() {
        if let Some((height, count)) = line.strip_prefix("room|").and_then(|room| room.split_once('|')) {
            assert_eq!(Correction::guesses_in(height.parse().unwrap()), count.parse::<usize>().unwrap(), "{line}");
            continue;
        }
        let [place, direction, guesses, widths, works, body, anchor, ready, rows, probes] = line.split('|').collect::<Vec<_>>()[..] else {
            panic!("{line}");
        };
        let [width, height, x, y] = numbers(place)[..] else { panic!("{line}") };
        let commands = match guesses.parse() {
            Ok(count) => {
                let guesses = (0..count).map(|index: usize| format!("guess {index}")).collect();
                Correction { range: 0..1, word: "w".into(), guesses }.commands()
            }
            Err(_) => EditCommand::EDITING.to_vec(),
        };
        let offered = |(command, works): (EditCommand, char)| OfferedCommand { title: command.title(localized), enabled: works == '1', command };
        let offer = EditOffer { commands: commands.into_iter().zip(works.chars()).map(offered).collect(), correction: None };
        let widest = numbers(widths).into_iter().fold(0., f64::max);
        let menu = EditMenu::new(Point { x, y }, offer, widest, Size { width, height }, direction == "rtl");
        assert_eq!(menu.frame, frame(body), "{line}");
        assert_eq!([menu.anchor.x, menu.anchor.y], numbers(anchor)[..], "{line}");
        assert_eq!(menu.is_ready(), ready == "ready", "{line}");
        let made: Vec<_> = menu.rows.iter().map(|row| (row.title.as_str(), row.frame)).collect();
        assert_eq!(made, rows.split(',').map(|row| row.split_once(':').unwrap()).map(|(title, at)| (title, frame(at))).collect::<Vec<_>>(), "{line}");
        for probe in probes.split(',') {
            let [x, y, row] = probe.split(' ').collect::<Vec<_>>()[..] else { panic!("{line}") };
            let hit = menu.row_at(Point { x: x.parse().unwrap(), y: y.parse().unwrap() });
            assert_eq!(hit, row.parse().ok(), "{probe} in {line}");
        }
    }
}

#[test]
fn a_field_offers_what_works_in_it_and_its_menu_stays_in_the_window() {
    let hex = concat!(
        "4c4f4f4d04000a0001740568656c6c6f0163023132044e616d6509596f7572206e616d650850617373776f7264065068726173650670687261736500020105020305040000000509000321000505250200",
        "bd00050600090003210005072502003f00020009000221000508f1000509002a0002220003082502010000000004000102030400000700",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let names = Arc::new(Translations::new([("uRl-iY-unG.title", "Ausschneiden")]).unwrap());
    let viewport = Size { width: 400., height: 300. };
    let mut surface = Surface { viewport, right_to_left: true, ..Surface::default() };
    let environment = Environment::default().with_translations(names);
    let mut page = Page::open_owned_with_environment(&bytes, Trust::App, &[], &[], environment, surface, &mut Host).unwrap();
    let fields: Vec<_> = page.snapshot().unwrap().session.instances()[1..].iter().map(|node| node.identity).collect();
    let [text, secure, secret, code] = fields[..] else { panic!("{fields:?}") };
    let works = |offer: &EditOffer| offer.commands.iter().map(|offered| if offered.enabled { '1' } else { '0' }).collect::<String>();

    let mut edit = TextEdit::new("hello", 0, false);
    for (field, unselected, selected) in [(text, "0000101", "0011110"), (secure, "0000101", "0000110"), (secret, "0000101", "0000110"), (code, "0000100", "0000100")] {
        edit.select(2, 2);
        assert_eq!(works(&page.edit_offer(field, &edit, None).unwrap()), unselected);
        edit.select(0, 5);
        assert_eq!(works(&page.edit_offer(field, &edit, None).unwrap()), selected);
    }
    let correction = Correction { range: 0..5, word: "hello".into(), guesses: vec!["hallo".into()] };
    for field in [secure, secret, code] {
        let offer = page.edit_offer(field, &edit, Some(correction.clone())).unwrap();
        assert!(offer.correction.is_none() && offer.commands.len() == 7);
    }
    let offer = page.edit_offer(text, &edit, Some(correction.clone())).unwrap();
    assert_eq!(works(&offer), "1110011110");
    let titles: Vec<_> = offer.commands.iter().map(|offered| offered.title.as_str()).collect();
    assert_eq!(titles, ["hallo", "Ignore Spelling", "Learn Spelling", "Undo", "Redo", "Ausschneiden", "Copy", "Paste", "Delete", "Select All"]);

    page.show_edit_menu(Point { x: 390., y: 20. }, offer, 170.5);
    let menu = page.edit_menus().open().unwrap();
    assert_eq!(menu.frame, Frame { x: 189., y: 0., width: 201., height: 300. });
    assert_eq!(menu.rows[0].frame.height, 25.4);
    let seen = |page: &Page<'_>| {
        let snapshot = page.snapshot().unwrap();
        (snapshot.edit_menus.iter().flatten().count(), snapshot.moves_on)
    };
    let mut step = |page: &mut Page<'_>, now, viewport| {
        (surface.now, surface.viewport) = (now, viewport);
        page.step(&[], &[], surface, &mut Host).unwrap();
        seen(page)
    };
    assert_eq!(step(&mut page, 1., viewport), (1, true));
    assert_eq!(step(&mut page, 3., viewport), (1, false));
    assert_eq!(page.edit_menus().open().unwrap().correction, Some(correction));
    assert_eq!(step(&mut page, 4., Size { width: 389., ..viewport }), (1, true));
    assert!(page.edit_menus().open().is_none());
    assert_eq!(step(&mut page, 5., viewport), (0, false));
}
