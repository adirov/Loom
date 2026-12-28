#![forbid(unsafe_code)]
use loom_runtime::binary::DecodeProfile;
use loom_runtime::display::{Effect, Grid, Scene, Stage, Step};
use loom_runtime::document::decode;
use loom_runtime::layout::box_model::Size;
use loom_runtime::layout::engine::TextAnswer;
use loom_runtime::layout::page::{PageLayout, TextHost, TextItem};
use loom_runtime::model::Trust;
use loom_runtime::session::{Event, Session};

// Divider().border(.blue, width: 2).cornerRadius(3).animation(duration: 0.4, curve: "easeInOut")
const BORDERED: &str = "4c4f4f4d06000800026f6e04626c7565056375727665086475726174696f6e0965617365496e4f7574066865696768740577696474680202030402060700010101000000010600041400050215000304130003062b0008000505049a9999999999d93f00000000080103c00203900300";
// Divider().clip().cornerRadius(on ? 13 : 1).animation(duration: 0.4, curve: "easeOut"), toggled by `toggle`
const CLIPPED: &str = "4c4f4f4d06000800026f6e056375727665086475726174696f6e07656173654f757406746f67676c650668656967687405776964746802020203020607000101010002050100080400031a070500030202010005000101000001010600032a00021301002b0008000504049a9999999999d93f00000105000000080103c00203900300";
const VIEWPORT: Size = Size {
    width: 200.0,
    height: 160.0,
};

struct Lines;

impl TextHost for Lines {
    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer {
            size: Size {
                width: item.text.len() as f64 * 8.0,
                height: 16.0,
            },
            reusable: true,
        }
    }

    fn image(&mut self, _: &str) -> Size {
        Size {
            width: 16.0,
            height: 16.0,
        }
    }
}

fn bytes(hex: &str) -> Vec<u8> {
    hex.as_bytes()
        .chunks_exact(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

fn scene(hex: &str, handler: Option<&'static str>, time: f64) -> Scene {
    let raw = bytes(hex);
    let document = decode(&raw, DecodeProfile::Bundled).unwrap();
    let mut session = Session::open(document, Trust::App).unwrap();
    let mut page = PageLayout::default();
    session.show(&mut page, &mut Lines, VIEWPORT).unwrap();
    let mut scene = Scene::default();
    page.scene_at(Stage::at(0.0), VIEWPORT, Grid::default(), &mut scene);
    if let Some(name) = handler {
        session.step(&[Event::Handler(name, &[])]).unwrap();
        session.show(&mut page, &mut Lines, VIEWPORT).unwrap();
    }
    page.scene_at(Stage::at(time), VIEWPORT, Grid::default(), &mut scene);
    scene
}

#[test]
fn an_animated_divider_rounds_its_border_but_not_its_fill() {
    let scene = scene(BORDERED, None, 0.0);
    let borders: Vec<_> = scene
        .commands
        .iter()
        .filter_map(|c| match c.step {
            Step::Border { shell, .. } => Some(shell.radii),
            _ => None,
        })
        .collect();
    assert_eq!(borders, [[3.0; 4]]);
    assert!(
        scene
            .commands
            .iter()
            .any(|c| matches!(c.step, Step::Content(_)))
    );
}

#[test]
fn a_clipping_divider_keeps_square_corners_while_its_radius_moves() {
    let scene = scene(CLIPPED, Some("toggle"), 0.1);
    let clips: Vec<_> = scene
        .commands
        .iter()
        .filter_map(|c| match c.step {
            Step::Group {
                effect: Effect::Clip(shell),
                ..
            } => Some(shell.radii),
            _ => None,
        })
        .collect();
    assert!(clips.iter().all(|radii| *radii == [0.0; 4]), "{clips:?}");
    assert!(
        scene
            .commands
            .iter()
            .any(|c| matches!(c.step, Step::Content(_)))
    );
}
