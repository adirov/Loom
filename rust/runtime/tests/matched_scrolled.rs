#![forbid(unsafe_code)]
use loom_runtime::binary::DecodeProfile;
use loom_runtime::display::{Display, Grid, Scene, Stage};
use loom_runtime::document::decode;
use loom_runtime::layout::box_model::Size;
use loom_runtime::layout::engine::TextAnswer;
use loom_runtime::layout::page::{PageLayout, TextHost, TextItem};
use loom_runtime::layout::tree::{Kind, NIL};
use loom_runtime::model::Trust;
use loom_runtime::session::{Event, Input, Session};

struct Cells;

impl TextHost for Cells {
    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer {
            size: Size {
                width: item.text.encode_utf16().count() as f64 * 8.0,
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
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

fn find(page: &PageLayout, session: &Session<'_>, e: u32, id: &str) -> Option<u32> {
    if e == NIL {
        return None;
    }
    if page.id(session, e) == id {
        return Some(e);
    }
    page.layout
        .tree
        .children(e)
        .iter()
        .find_map(|&child| find(page, session, child, id))
}

/// Where the painter puts the left edge of the element: a matched flight turns the layout frame into its
/// shown place, then the painter moves everything in a scrolling view to whole pixels of the scale.
fn painted_left(page: &PageLayout, list: &Display, e: u32, grid: Grid) -> f64 {
    let at = list
        .layers
        .iter()
        .position(|layer| layer.element == e)
        .unwrap();
    let frame = list.layers[at].frame;
    let flight = list
        .flight_groups()
        .iter()
        .find(|group| (group.start as usize..(group.start + group.count) as usize).contains(&at));
    let x = flight
        .map_or(frame, |group| group.transform.bounds(frame))
        .x;
    let (mut parent, mut slack) = (page.layout.tree.n(e).parent, 0.0);
    while parent != NIL {
        if matches!(
            page.layout.tree.n(parent).kind,
            Kind::Scroll | Kind::HScroll
        ) {
            let offset = page.layout.tree.offset(parent).x;
            let pixels = grid.density();
            slack += offset - (offset * pixels).round() / pixels;
        }
        parent = page.layout.tree.n(parent).parent;
    }
    x + slack
}

#[test]
fn a_matched_view_in_a_scrolling_view_starts_where_the_painter_put_the_old_one() {
    let data = bytes(include_str!("fixtures/matched-scrolled.txt").trim_end());
    let window = Size {
        width: 300.0,
        height: 40.0,
    };
    for backing in [1.25, 1.5] {
        let grid = Grid {
            backing,
            factor: 1.0,
        };
        let mut session =
            Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let (mut page, mut scene, mut list) =
            (PageLayout::default(), Scene::default(), Display::default());
        page.show(&mut session, &mut Cells, window).unwrap();
        page.display_at(Stage::at(1.0), window, grid, &mut list);
        page.scene_at(Stage::at(1.0), window, grid, &mut scene);
        let mut moved = 0;
        for (round, tab) in [3, 6, 2, 8, 1, 5].into_iter().enumerate() {
            // the flight of the last choice is over, the new one starts at the moment of the choice
            let now = 1.0 + 10.0 * (round + 1) as f64;
            page.display_at(Stage::at(now - 5.0), window, grid, &mut list);
            page.scene_at(Stage::at(now - 5.0), window, grid, &mut scene);
            let line = find(&page, &session, page.root(), "line").unwrap();
            let old = painted_left(&page, &list, line, grid);
            session
                .step(&[Event::Handler("choose", &[Input::Int(tab)])])
                .unwrap();
            page.show(&mut session, &mut Cells, window).unwrap();
            page.display_at(Stage::at(now), window, grid, &mut list);
            page.scene_at(Stage::at(now), window, grid, &mut scene);
            let line = find(&page, &session, page.root(), "line").unwrap();
            let now_left = painted_left(&page, &list, line, grid);
            assert!(
                (now_left - old).abs() < 1e-9,
                "{backing}x, tab {tab}: starts at {now_left}, the old one stood at {old}"
            );
            moved += 1;
        }
        assert_eq!(moved, 6);
    }
}
