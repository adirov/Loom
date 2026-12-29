#![forbid(unsafe_code)]
use loom_runtime::{
    binary::DecodeProfile,
    display::{Grid, Scene, Stage, Step},
    document::decode,
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{PageLayout, TextHost, TextItem},
        tree::Kind,
    },
    model::{SlotId, Trust},
    session::{Event, Input, Session},
};

struct Host;

impl TextHost for Host {
    fn segment_width(&mut self, label: &str, _: f32) -> Option<f64> {
        Some(label.len() as f64 * 7.)
    }

    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer {
            size: Size::default(),
            reusable: true,
        }
    }

    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

const SIZE: Size = Size {
    width: 400.,
    height: 120.,
};

fn widths(session: &mut Session<'_>, page: &mut PageLayout, frames_only: bool) -> Vec<f64> {
    page.frames_only = frames_only;
    session.show(page, &mut Host, SIZE).unwrap();
    page.frames_only = false;
    let mut scene = Scene::default();
    let grid = Grid {
        factor: 1.,
        backing: 2.,
    };
    page.scene_at(Stage::at(0.), SIZE, grid, &mut scene);
    let frames = scene.commands.iter().filter_map(|c| match c.step {
        Step::Control {
            kind: Kind::Segments,
            frame,
        } => Some(frame.width),
        _ => None,
    });
    frames.collect()
}

fn set(session: &mut Session<'_>, page: &mut PageLayout, titles: [(&str, &[Input<'_>]); 2]) -> Vec<f64> {
    let rows = titles.map(|(title, icons)| {
        [
            ("id", Input::Text(title)),
            ("title", Input::Text(title)),
            ("icons", Input::List(icons)),
        ]
    });
    let rows = rows.each_ref().map(|row| Input::Record(row));
    session
        .step(&[Event::Set(SlotId(0), Input::List(&rows))])
        .unwrap();
    widths(session, page, false)
}

#[test]
fn segments_take_the_width_of_changed_titles_and_icons() {
    let hex = include_str!("fixtures/segment-titles.txt").trim();
    let bytes: Vec<_> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    let document = decode(&bytes, DecodeProfile::Bundled).unwrap();
    let mut session = Session::open(document, Trust::App).unwrap();
    let mut page = PageLayout::default();
    assert_eq!(widths(&mut session, &mut page, false), [82., 112.]);
    let mut frames_only = PageLayout::default();
    assert_eq!(widths(&mut session, &mut frames_only, true), [82., 112.]);
    let icons = [Input::Text("star"), Input::Text("gift")];
    assert_eq!(set(&mut session, &mut page, [("One", &[]), ("Two", &icons[..1])]), [102., 132.]);
    let mut frames_only = PageLayout::default();
    assert_eq!(widths(&mut session, &mut frames_only, true), [102., 132.]);
    assert_eq!(set(&mut session, &mut page, [("One", &[]), ("Two", &icons)]), [121., 151.]);
    assert_eq!(set(&mut session, &mut page, [("One", &[]), ("Longer", &[])]), [103., 133.]);
}
