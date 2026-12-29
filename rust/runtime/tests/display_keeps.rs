#![forbid(unsafe_code)]
use loom_runtime::binary::DecodeProfile;
use loom_runtime::display::{Display, DisplayLayer, Effect, Grid, Scene, Stage, Step, Theme};
use loom_runtime::document::decode;
use loom_runtime::layout::box_model::Size;
use loom_runtime::layout::engine::TextAnswer;
use loom_runtime::layout::page::{PageLayout, TextHost, TextItem};
use loom_runtime::layout::tree::Kind;
use loom_runtime::model::Trust;
use loom_runtime::session::{Event, Input, Session};

const PAGE: &str = include_str!("fixtures/display-rows.txt");
const EFFECTS: &str = include_str!("fixtures/display-effects.txt");
const PINS: &str = include_str!("fixtures/display-pins.txt");
const FLIGHTS: &str = include_str!("fixtures/display-flights.txt");
const ROW_BRANCH: &str = include_str!("fixtures/display-row-branch.txt");
const TALL: Size = Size {
    width: 420.0,
    height: 700.0,
};
const SHORT: Size = Size {
    width: 380.0,
    height: 333.0,
};

struct Lines;

impl TextHost for Lines {
    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        let width = if item.text.contains('9') { 7.3 } else { 7.25 };
        TextAnswer {
            size: Size {
                width: item.text.len() as f64 * width,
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

#[derive(Clone, Copy, Debug)]
enum Act {
    Wheel(usize, f64),
    Do(&'static str),
    Grow(i64),
    Wear(bool),
    Zoom(f64),
    Fit(Size),
}

struct Shown<'a> {
    page: PageLayout,
    session: Session<'a>,
    display: Display,
    viewport: Size,
    grid: Grid,
}

impl<'a> Shown<'a> {
    fn open(bytes: &'a [u8]) -> Self {
        let document = decode(bytes, DecodeProfile::Bundled).unwrap();
        let mut page = PageLayout::default();
        page.row_keep = Some(4.0);
        page.layout.right_to_left = true;
        let mut shown = Self {
            page,
            session: Session::open(document, Trust::App).unwrap(),
            display: Display::default(),
            viewport: TALL,
            grid: Grid::default(),
        };
        shown.show();
        shown
    }

    fn act(&mut self, act: Act) {
        match act {
            Act::Wheel(at, by) => {
                let elements =
                    (0..self.session.instances().len()).filter_map(|i| self.page.element(i));
                let scrolls =
                    |&e: &u32| matches!(self.page.layout.n(e).kind, Kind::Scroll | Kind::HScroll);
                if let Some(scroll) = elements.filter(scrolls).nth(at) {
                    self.page.scroll_by(scroll, by);
                }
            }
            Act::Do(name) => self.session.step(&[Event::Handler(name, &[])]).unwrap(),
            Act::Grow(row) => self
                .session
                .step(&[Event::Handler("grow", &[Input::Int(row)])])
                .unwrap(),
            Act::Wear(dark) => self
                .page
                .wear(Theme::standard(dark), &self.session)
                .unwrap(),
            Act::Zoom(factor) => self.grid.factor = factor,
            Act::Fit(size) => self.viewport = size,
        }
    }

    fn offset(&self) -> f64 {
        let tree = &self.page.layout;
        let mut elements = (0..self.session.instances().len()).filter_map(|i| self.page.element(i));
        let scroll = elements.find(|&e| tree.n(e).kind == Kind::Scroll);
        tree.offset(scroll.unwrap()).y
    }

    fn present(&mut self, time: f64) {
        self.session
            .show(&mut self.page, &mut Lines, self.viewport)
            .unwrap();
        self.page
            .display_at(Stage::at(time), self.viewport, self.grid, &mut self.display);
        assert!(self.display.is_complete());
    }

    fn show(&mut self) {
        self.session
            .show(&mut self.page, &mut Lines, self.viewport)
            .unwrap();
        self.page
            .display(self.viewport, self.grid, &mut self.display);
        assert!(self.display.is_complete());
    }
}

fn page(hex: &str) -> Vec<u8> {
    let hex = hex.trim();
    let digits = (0..hex.len()).step_by(2);
    digits
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

#[test]
fn successive_exits_keep_sibling_order_when_the_next_stack_inserts_a_view() {
    let bytes = page(include_str!("fixtures/display-exit-followers.txt"));
    let mut shown = Shown::open(&bytes);
    shown.present(1.0);
    shown.act(Act::Do("next"));
    shown.present(1.0);
    let first = &shown.display.drawing().unwrap().exits.samples;
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].before, Some(0));
    shown.act(Act::Do("next"));
    shown.present(1.0);
    let exits = &shown.display.drawing().unwrap().exits.samples;
    assert_eq!(exits.len(), 2);
    assert_eq!([exits[0].frame.width, exits[1].frame.width], [20., 21.]);
    assert_eq!(exits[1].before, Some(0));
    assert_eq!(exits[0].before, exits[1].before);
}

#[test]
fn overlapping_exits_keep_sibling_order_without_moving_the_other_stack() {
    let bytes = page(include_str!("fixtures/display-exit-order.txt"));
    let mut shown = Shown::open(&bytes);
    shown.present(1.0);
    let ids = |s: &Shown<'_>| s.display.drawing().unwrap().exits.samples.iter().map(|exit| exit.id).collect::<Vec<_>>();
    shown.session.step(&[Event::Handler("remove", &[Input::Int(2)])]).unwrap();
    shown.present(1.0);
    shown.present(1.1);
    let first = ids(&shown);
    assert_eq!(first.len(), 4);
    shown.session.step(&[Event::Handler("remove", &[Input::Int(3)])]).unwrap();
    shown.present(1.1);
    let next = ids(&shown);
    let added = *next.iter().find(|id| !first.contains(id)).unwrap();
    assert_eq!(next, [first[0], added, first[2], first[3], first[1]]);
}

#[test]
fn views_that_leave_in_any_order_stay_in_the_order_they_were_painted_in() {
    let bytes = page(include_str!("fixtures/display-exit-places.txt"));
    for code in 0..256 {
        let order = [0, 2, 4, 6].map(|shift| code >> shift & 3);
        if (0..4).any(|view| !order.contains(&view)) {
            continue;
        }
        let mut shown = Shown::open(&bytes);
        shown.present(1.0);
        let mut left = Vec::new();
        for (step, view) in order.into_iter().enumerate() {
            shown.session.step(&[Event::Handler("hide", &[Input::Int(view)])]).unwrap();
            shown.present(1.1 + step as f64 * 0.1);
            left.push(10. + view as f64);
            left.sort_by(f64::total_cmp);
            let samples = &shown.display.drawing().unwrap().exits.samples;
            let painted: Vec<_> = samples.iter().map(|exit| exit.frame.width).collect();
            let places: Vec<_> = samples.iter().map(|exit| exit.before.unwrap_or(usize::MAX)).collect();
            let mut drawn: Vec<_> = places.into_iter().zip(painted).collect();
            drawn.sort_by_key(|&(place, _)| place);
            assert_eq!(drawn.into_iter().map(|(_, width)| width).collect::<Vec<_>>(), left, "{order:?}");
        }
    }
}

#[test]
fn what_is_kept_is_what_would_be_written_anew() {
    let bytes = page(PAGE);
    let (mut kept, mut anew) = (Shown::open(&bytes), Shown::open(&bytes));
    let changes = [
        Act::Do("paint"),
        Act::Do("lift"),
        Act::Grow(4),
        Act::Wheel(1, 7.0),
        Act::Do("turn"),
        Act::Do("drop"),
        Act::Wear(true),
        Act::Zoom(1.5),
        Act::Fit(SHORT),
        Act::Wheel(0, 411.0),
        Act::Do("paint"),
        Act::Do("spot"),
        Act::Do("lift"),
        Act::Do("squeeze"),
        Act::Do("turn"),
        Act::Fit(TALL),
        Act::Do("squeeze"),
        Act::Wheel(0, -90.0),
        Act::Do("turn"),
        Act::Grow(9),
        Act::Do("turn"),
        Act::Wheel(2, 11.7),
        Act::Do("drop"),
        Act::Grow(12),
        Act::Wear(false),
    ];
    let wheels = [0.0, 8.0, 0.3, 61.0, -8.0, -0.7, 0.1];
    let (mut all, mut held) = (0, 0);
    for turn in 0..6 {
        for change in changes {
            for by in wheels {
                let act = if by == 0.0 {
                    change
                } else {
                    Act::Wheel(0, by + turn as f64 / 3.0)
                };
                anew.display = Display::default();
                for shown in [&mut kept, &mut anew] {
                    shown.act(act);
                    shown.show();
                }
                assert_eq!(kept.display.layers, anew.display.layers, "{change:?} {by}");
                assert_eq!(kept.display.ops, anew.display.ops, "{change:?} {by}");
                assert_eq!(anew.display.kept_layers(), 0);
                all += kept.display.layers.len();
                held += kept.display.kept_layers();
            }
        }
    }
    assert!(kept.offset() > 400.0, "{}", kept.offset());
    assert!(held * 3 > all, "{held} of {all}");
}

#[test]
fn a_frame_without_a_new_row_writes_the_edges_and_allocates_nothing() {
    let bytes = page(PAGE);
    let mut shown = Shown::open(&bytes);
    let mut buffers = Vec::new();
    let mut places = Vec::new();
    let mut frames = 0;
    for turn in 0..90 {
        let before = shown.session.revision();
        shown.act(Act::Wheel(0, if turn / 30 % 2 == 0 { 2.0 } else { -2.0 }));
        shown.show();
        if turn < 60 || shown.session.revision() != before {
            continue;
        }
        frames += 1;
        places.push(shown.offset());
        let display = &shown.display;
        let (kept, all) = (display.kept_layers(), display.layers.len());
        assert!(kept * 5 > all * 3, "{kept} of {all}");
        let buffer = (display.layers.as_ptr(), display.ops.as_ptr());
        if !buffers.contains(&buffer) {
            buffers.push(buffer);
        }
    }
    assert!(places.windows(2).all(|pair| pair[0] != pair[1]));
    assert!(
        frames > 20 && buffers.len() == 2,
        "{frames} {}",
        buffers.len()
    );
}

#[test]
fn rows_with_masks_transforms_glass_and_effects_are_kept_and_moved_rightly() {
    let bytes = page(EFFECTS);
    let (mut kept, mut anew) = (Shown::open(&bytes), Shown::open(&bytes));
    let mut scenes = [Scene::default(), Scene::default()];
    let (mut all, mut held) = (0, 0);
    for turn in 0..160 {
        let changes = turn % 20 == 19;
        let act = if changes {
            Act::Do("change")
        } else {
            Act::Wheel(0, [8.0, 0.3, 21.0, -8.0, 0.7][turn % 5])
        };
        anew.display = Display::default();
        for (shown, scene) in [&mut kept, &mut anew].into_iter().zip(&mut scenes) {
            shown.act(act);
            shown.show();
            let stage = Stage::at(turn as f64 / 60.0);
            shown
                .page
                .scene_at(stage, shown.viewport, shown.grid, scene);
        }
        assert_eq!(kept.display.layers, anew.display.layers, "{turn}");
        assert_eq!(kept.display.ops, anew.display.ops, "{turn}");
        assert_eq!(scenes[0].commands, scenes[1].commands, "{turn}");
        if !changes && turn % 20 > 2 {
            all += kept.display.layers.len();
            held += kept.display.kept_layers();
        }
    }
    let scene = &scenes[0];
    assert!(!scene.masks.is_empty() && !scene.matrices.is_empty() && !scene.glass.is_empty());
    assert!(kept.offset() > 400.0, "{}", kept.offset());
    assert!(held * 3 > all * 2, "{held} of {all}");
}

#[test]
fn nothing_is_kept_while_an_element_flies_and_scrolling_keeps_again_afterwards() {
    let bytes = page(FLIGHTS);
    let (mut kept, mut anew) = (Shown::open(&bytes), Shown::open(&bytes));
    let (mut entered, mut matched, mut held) = (0, 0, 0);
    for turn in 0..160 {
        let act = match turn {
            20 | 50 | 90 | 100 => Act::Do("enter"),
            80 | 120 => Act::Do("pair"),
            _ => Act::Wheel(0, [8.0, 0.3, 21.0, -8.0, 0.7][turn % 5]),
        };
        anew.display = Display::default();
        for shown in [&mut kept, &mut anew] {
            shown.act(act);
            shown
                .session
                .show(&mut shown.page, &mut Lines, shown.viewport)
                .unwrap();
            let stage = Stage::at(turn as f64 / 60.0);
            shown
                .page
                .display_at(stage, shown.viewport, shown.grid, &mut shown.display);
        }
        let flights = |shown: &Shown| format!("{:?}", shown.display.flight_groups());
        assert_eq!(kept.display.layers, anew.display.layers, "{turn}");
        assert_eq!(kept.display.ops, anew.display.ops, "{turn}");
        assert_eq!(flights(&kept), flights(&anew), "{turn}");
        if !kept.display.flight_groups().is_empty() {
            assert_eq!(kept.display.kept_layers(), 0, "{turn}");
            *(if turn < 80 {
                &mut entered
            } else {
                &mut matched
            }) += 1;
        }
        held += usize::from(kept.display.kept_layers() > 0);
    }
    assert!(
        entered > 3 && matched > 3 && held > 80,
        "{entered} {matched} {held}"
    );
}

#[test]
fn first_realization_does_not_animate_but_appending_to_visible_rows_does() {
    use loom_runtime::model::SlotId;

    let bytes = page(FLIGHTS);
    let mut shown = Shown::open(&bytes);
    shown.act(Act::Do("enter"));
    let mut update = |rows: &[Input<'_>], time| {
        shown
            .session
            .step(&[Event::Set(SlotId(0), Input::List(rows))])
            .unwrap();
        shown
            .session
            .show(&mut shown.page, &mut Lines, shown.viewport)
            .unwrap();
        shown.page.display_at(
            Stage::at(time),
            shown.viewport,
            shown.grid,
            &mut shown.display,
        );
        assert!(shown.display.is_complete());
        shown.page.has_entrances()
    };
    assert!(!update(&[], 1.0));
    assert!(!update(&[Input::Int(0)], 1.1));
    assert!(update(&[Input::Int(0), Input::Int(1)], 1.2));
}

#[test]
fn what_appears_below_the_window_is_at_rest_when_it_scrolls_in() {
    let bytes = page(FLIGHTS);
    let groups = |by| {
        let mut shown = Shown::open(&bytes);
        shown.present(1.0);
        shown.act(Act::Do("enter"));
        shown.present(1.01);
        shown.act(Act::Wheel(0, by));
        shown.present(1.03);
        shown.display.flight_groups().len()
    };
    assert_eq!([0.0, 400.0, 720.0].map(groups), [18, 8, 0]);
}

#[test]
fn a_branch_replaced_inside_a_row_is_shown_at_once_and_one_outside_the_list_fades_in() {
    let bytes = page(ROW_BRANCH);
    let mut shown = Shown::open(&bytes);
    shown.present(1.0);
    assert!(!shown.page.has_entrances());
    let pick = Event::Handler("pick", &[Input::Int(1)]);
    shown.session.step(&[pick]).unwrap();
    shown.present(1.1);
    assert!(!shown.page.has_entrances());
    shown.act(Act::Do("reveal"));
    shown.present(1.2);
    assert!(shown.page.has_entrances());
}

#[test]
fn rows_animate_in_by_their_keys_and_only_among_the_rows_that_were_shown() {
    use loom_runtime::model::SlotId;

    let bytes = page(include_str!("fixtures/row-keys.txt"));
    let animates = |before: std::ops::Range<i64>, wheel: f64, step: &dyn Fn(&mut Session<'_>)| {
        let rows: Vec<_> = before.map(Input::Int).collect();
        let mut shown = Shown::open(&bytes);
        shown.present(1.0);
        shown.session.step(&[Event::Set(SlotId(0), Input::List(&rows))]).unwrap();
        shown.present(1.1);
        shown.act(Act::Wheel(0, wheel));
        shown.present(2.0);
        shown.present(2.1);
        assert!(!shown.page.has_entrances());
        step(&mut shown.session);
        shown.present(2.2);
        shown.page.has_entrances()
    };
    let set = |rows: std::ops::Range<i64>| {
        move |session: &mut Session<'_>| {
            let rows: Vec<_> = rows.clone().map(Input::Int).collect();
            session.step(&[Event::Set(SlotId(0), Input::List(&rows))]).unwrap();
        }
    };
    let rekey = |session: &mut Session<'_>| {
        session.step(&[Event::Set(SlotId(1), Input::Int(1))]).unwrap();
    };
    let fill = |session: &mut Session<'_>| {
        session.step(&[Event::Handler("fill", &[])]).unwrap();
    };
    assert!(animates(0..3, 0.0, &rekey));
    assert!(animates(0..3, 0.0, &set(10..13)));
    assert!(animates(0..2, 0.0, &set(0..3)));
    assert!(!animates(0..60, 0.0, &rekey));
    assert!(!animates(0..60, 400.0, &rekey));
    assert!(!animates(0..60, 400.0, &set(100..160)));
    assert!(!animates(0..60, 400.0, &set(0..80)));
    assert!(!animates(0..0, 0.0, &set(0..3)));
    assert!(!animates(0..0, 0.0, &fill));
}

#[test]
fn a_new_last_row_animates_in_when_the_row_above_it_changes_too() {
    use loom_runtime::model::SlotId;
    use loom_runtime::session::ListOp;

    const ROWS: &str = "4c4f4f4d0600080004726f7773026964046e616d650161046d61726b012e08666164652f302e3301020203000201060308000300050408000302050408000304050405050600030101000202000302040200030301010a0200040300030001020b00033c330005070010000227010028010101000d00010100030001010c00000102030000070000";
    let bytes = page(ROWS);
    let row = |id| [("id", Input::Int(id)), ("name", Input::Text("a"))];
    let animates = |count: i64, wheel, changed: Option<i64>| {
        let mut shown = Shown::open(&bytes);
        let edit = |shown: &mut Shown<'_>, ops: &[ListOp<'_>]| {
            shown.session.step(&[Event::ListOps { slot: SlotId(0), field: None, generation: None, ops }]).unwrap();
        };
        shown.present(1.0);
        for id in 3..count {
            edit(&mut shown, &[ListOp::Insert { at: id, record: Input::Record(&row(id)) }]);
        }
        shown.present(1.1);
        shown.act(Act::Wheel(0, wheel));
        shown.present(2.0);
        shown.present(2.1);
        assert!(!shown.page.has_entrances());
        let new = row(100);
        let mut ops = vec![ListOp::Insert { at: count, record: Input::Record(&new) }];
        if let Some(id) = changed {
            ops.push(ListOp::Patch { key: Input::Int(id), fields: &[("name", Input::Text("b"))], at: None });
        }
        edit(&mut shown, &ops);
        shown.present(2.2);
        shown.page.has_entrances()
    };
    for count in [3, 4, 5, 9] {
        for changed in [None, Some(0), Some(1), Some(count - 1)] {
            assert!(animates(count, 0.0, changed), "{count} rows, {changed:?} changed");
        }
    }
    for changed in [None, Some(0), Some(59)] {
        assert!(!animates(60, 400.0, changed), "{changed:?} changed");
    }
}

#[test]
fn live_host_attachments_do_not_share_the_static_layer_cache() {
    let bytes = page(PAGE);
    let mut shown = Shown::open(&bytes);
    let viewport = shown.viewport;
    let grid = shown.grid;
    let page = &mut shown.page;
    let display = &mut shown.display;
    assert!(!page.display(viewport, grid, display));
    assert!(page.display_at(Stage::at(1.), viewport, grid, display));
    assert!(page.display(viewport, grid, display));
    assert!(!page.display(viewport, grid, display));
}

#[test]
fn plain_text_metrics_do_not_imply_a_wrapping_field_editor() {
    let bytes = page(PAGE);
    let shown = Shown::open(&bytes);
    let prompt = || TextItem {
        text: "A long prompt on a narrow screen",
        line_limit: 0,
        instance: 0,
    };
    assert!(Lines.text(prompt(), 60.).size.width > 60.);
    assert!(Lines.field_prompt(prompt(), 60., &shown.session, &[]).is_none());
}

#[test]
fn plain_stacks_and_leaves_match_the_full_scene_during_scroll() {
    use loom_runtime::display::Scene;

    let bytes = page(PAGE);
    let mut shown = Shown::open(&bytes);
    let mut replay = Scene::default();
    for backing in [1., 2.] {
        shown.grid.backing = backing;
        for action in [
            Act::Wheel(0, 240.),
            Act::Do("turn"),
            Act::Do("lift"),
            Act::Do("paint"),
            Act::Grow(6),
            Act::Wheel(0, -106.5),
            Act::Do("drop"),
            Act::Wear(true),
        ] {
            shown.act(action);
            shown.show();
            let mut scene = Scene::default();
            shown.page.scene(shown.viewport, shown.grid, &mut scene);
            assert!(scene.is_complete() && !scene.commands.is_empty());
            assert!(shown.page.display_scene(&shown.display, &mut replay));
            assert_eq!(scene.commands, replay.commands, "{action:?} at {backing}x");
        }
    }
}

#[test]
fn changing_a_parent_font_remeasures_unchanged_child_text() {
    use loom_runtime::model::SlotId;
    struct Heading(f64);
    impl TextHost for Heading {
        fn text(&mut self, item: TextItem<'_>, width: f64) -> TextAnswer {
            let heading = item.text == "Heading";
            let mut answer = Lines.text(item, width);
            if heading {
                answer.size.width = self.0;
            }
            answer
        }

        fn image(&mut self, name: &str) -> Size {
            Lines.image(name)
        }
    }

    let bytes = page(PAGE);
    let mut document = decode(&bytes, DecodeProfile::Bundled).unwrap();
    let root = document.tree.nodes[document.root.0 as usize];
    let range = root.properties;
    let at = range.slice(&document.tree.properties).unwrap().iter().position(|p| p.key == 257).unwrap();
    document.tree.properties[range.start as usize + at].key = 26;
    let mut session = Session::open(document, Trust::App).unwrap();
    let mut layout = PageLayout::default();
    let mut width = |weight, measured| {
        session.step(&[Event::Set(SlotId(3), Input::Text(weight))]).unwrap();
        layout.show(&mut session, &mut Heading(measured), TALL).unwrap();
        let tree = &layout.layout.tree;
        tree.n(tree.children(layout.root())[0]).frame.width
    };
    assert_eq!(width("semibold", 52.) - width("regular", 50.), 2.);
}

#[test]
fn a_header_that_sticks_is_drawn_once_and_at_its_place_while_rows_are_kept() {
    let bytes = page(PINS);
    let (mut kept, mut anew) = (Shown::open(&bytes), Shown::open(&bytes));
    let (mut held, mut stuck) = (0, [0; 2]);
    for turn in 0..400 {
        let by = [9.0, 17.25, 31.0, -4.0, 0.5][turn / 3 % 5] * if turn / 90 % 2 == 0 { 1.0 } else { -1.0 };
        let act = if turn % 97 == 96 { Act::Do("drop") } else { Act::Wheel(turn / 5 % 2, by) };
        anew.display = Display::default();
        for shown in [&mut kept, &mut anew] {
            shown.act(act);
            shown.present(turn as f64 / 60.0);
        }
        assert_eq!(kept.display.layers, anew.display.layers, "{turn} {act:?}");
        assert_eq!(kept.display.ops, anew.display.ops, "{turn} {act:?}");
        held += kept.display.kept_layers();
        for (at, top) in [60.0, 430.0].into_iter().enumerate() {
            let sticks = |layer: &DisplayLayer| layer.frame.y == top && layer.frame.width == 420.0;
            stuck[at] += kept.display.layers.iter().filter(|&layer| sticks(layer)).count();
        }
    }
    assert!(held > 400 && stuck[0] > 100 && stuck[1] > 20, "{held} {stuck:?}");
}

#[test]
fn kept_rows_use_each_parents_clip_when_the_visible_rows_change() {
    let bytes = page(include_str!("fixtures/strip-motion.txt"));
    let (mut kept, mut anew) = (Shown::open(&bytes), Shown::open(&bytes));
    let bits = |layer: &DisplayLayer| {
        let c = layer.clip;
        [c.x, c.y, c.width, c.height].map(f64::to_bits)
    };
    for action in [Act::Do("add"), Act::Wheel(0, 12.25), Act::Wheel(0, 50.3), Act::Wheel(0, -52.3)] {
        anew.display = Display::default();
        for shown in [&mut kept, &mut anew] {
            shown.act(action);
            shown.show();
        }
        assert!(kept.display.layers.iter().map(bits).eq(anew.display.layers.iter().map(bits)), "{action:?}");
    }
    assert!(kept.display.kept_layers() > 0);
}

#[test]
fn changes_inside_a_clipped_container_invalidate_kept_display_layers() {
    let bytes = page(include_str!("fixtures/clipped-branch.txt"));
    let (mut kept, mut anew) = (Shown::open(&bytes), Shown::open(&bytes));
    for action in [
        Act::Do("nudge"),
        Act::Do("show"),
        Act::Do("swap"),
        Act::Do("paint"),
    ] {
        anew.display = Display::default();
        for shown in [&mut kept, &mut anew] {
            shown.act(action);
            shown.show();
        }
        assert_eq!(kept.display.layers, anew.display.layers, "{action:?}");
        assert_eq!(kept.display.ops, anew.display.ops, "{action:?}");
    }
}

fn check_prefetched_pictures(viewport: Size, start: f64, distance: impl Fn(usize) -> f64) {
    let bytes = page(PINS);
    let mut shown = Shown::open(&bytes);
    shown.act(Act::Fit(viewport));
    shown.show();
    let scroll = (0..shown.session.instances().len())
        .filter_map(|i| shown.page.element(i))
        .find(|&e| shown.page.layout.n(e).kind == Kind::Scroll)
        .unwrap();
    let move_by = |shown: &mut Shown<'_>, by| {
        shown.page.scroll_by(scroll, by);
        shown.page.look_ahead(scroll, by, 0.);
        shown.show();
    };
    let pictures = |shown: &Shown<'_>| {
        shown.display.layers.iter().map(|layer| layer.instance).collect::<Vec<_>>()
    };
    for by in [start, 0.25, -0.25] {
        move_by(&mut shown, by);
    }
    let initial = pictures(&shown);
    assert!(!initial.is_empty());
    let mut previous = initial.clone();
    let mut added = 0;
    for step in 0..60 {
        let before = shown.offset();
        move_by(&mut shown, distance(step));
        assert_ne!(shown.offset(), before);
        let next = pictures(&shown);
        added += next.iter().filter(|id| !previous.contains(id)).count();
        previous = next;
    }
    assert_eq!(added, 0);
    assert_eq!(previous, initial);
    move_by(&mut shown, 700.);
    assert_ne!(pictures(&shown), initial);
}

#[test]
fn a_small_scroll_reversal_keeps_the_pictures_outside_the_viewport() {
    check_prefetched_pictures(TALL, 420., |step| if step % 6 < 3 { 0.5 } else { -0.5 });
}

#[test]
fn fractional_scrolling_keeps_the_same_prefetched_pictures() {
    let start = 100.;
    check_prefetched_pictures(Size { width: 380., height: 320. }, start, |step| {
        let at = |i: usize| start + i as f64 * 0.4;
        at(step + 1) - at(step)
    });
}

#[test]
fn what_slides_over_the_kept_rows_is_what_a_new_display_would_show() {
    let bytes = page(PINS);
    let (mut slid, mut pins, mut widest) = (0, 0, 0.0_f64);
    for turn in 0..160 {
        let way = if turn % 5 == 4 { -1.0 } else { 1.0 };
        let mut shown = Shown::open(&bytes);
        let scroll = (0..shown.session.instances().len())
            .filter_map(|i| shown.page.element(i))
            .find(|&e| shown.page.layout.n(e).kind == Kind::Scroll)
            .unwrap();
        let steps = [turn as f64 * 11.0 + 40.0, 9.0 * way];
        for by in steps {
            shown.page.scroll_by(scroll, by);
            shown.page.look_ahead(scroll, by, 0.);
            shown.present(turn as f64);
        }
        let Some((pinned, range)) = shown.page.slides_freely(&shown.session, scroll, TALL) else { continue };
        let before = shown.display.layers.clone();
        for part in [0.0, 0.3, 0.7, 1.0] {
            let distance = (range[0] + (range[1] - range[0]) * part).trunc();
            let mut moved = Shown::open(&bytes);
            for by in steps {
                moved.page.scroll_by(scroll, by);
                moved.page.look_ahead(scroll, by, 0.);
                moved.present(turn as f64);
            }
            moved.page.scroll_by(scroll, distance);
            moved.present(turn as f64);
            let seen = |page: &PageLayout, layers: &[DisplayLayer], by: f64| {
                let mut seen: Vec<_> = layers
                    .iter()
                    .filter(|layer| layer.element != scroll && page.is_inside(layer.element, scroll))
                    .map(|layer| {
                        let holds = pinned.iter().any(|&e| e == layer.element || page.is_inside(layer.element, e));
                        let y = if by != 0.0 && !holds { layer.frame.y - by } else { layer.frame.y };
                        [y, layer.frame.height, layer.frame.width, layer.frame.x].map(|v| (v * 100.0).round() as i64)
                    })
                    .filter(|[y, height, ..]| *height < 30_000 && *y < 31_000 && y + height > 1_000)
                    .collect();
                seen.sort_unstable();
                seen
            };
            assert_eq!(seen(&shown.page, &before, distance), seen(&moved.page, &moved.display.layers, 0.0), "{turn} {range:?} {distance}");
            slid += 1;
            pins += usize::from(!pinned.is_empty() && distance != 0.0);
            widest = widest.max(distance);
        }
    }
    assert!(slid > 200 && pins > 50 && widest > 50.0, "{slid} {pins} {widest}");
}

#[test]
fn a_tile_leaving_a_blurred_list_keeps_fading_inside_its_clip() {
    let bytes = page(include_str!("fixtures/display-leave-blur.txt"));
    let mut shown = Shown::open(&bytes);
    shown.present(1.0);
    shown.present(1.05);
    assert_eq!(shown.display.drawing().unwrap().exits.sources.len(), 2);
    shown.session.step(&[Event::Handler("pick", &[Input::Int(1)])]).unwrap();
    for now in [1.1, 1.15] {
        shown.present(now);
        assert_eq!(shown.display.drawing().unwrap().exits.samples.len(), 1);
    }
    shown.present(2.0);
    assert!(shown.display.drawing().unwrap().exits.samples.is_empty());
}

#[test]
fn a_hosted_view_isnt_asked_for_while_its_entrance_is_unseen() {
    let bytes = page(include_str!("fixtures/display-hidden-entrance.txt"));
    let mut shown = Shown::open(&bytes);
    shown.present(1.0);
    shown.session.step(&[Event::Handler("show", &[])]).unwrap();
    let seen = [1.0, 1.0, 1.016].map(|now| {
        shown.present(now);
        let commands = &shown.display.drawing().unwrap().commands;
        let fills = commands.iter().filter(|command| matches!(command.step, Step::Fill { .. })).count();
        let hosted = commands.iter().filter(|command| matches!(command.step, Step::Control { kind: Kind::Media, .. })).count();
        (fills, hosted)
    });
    assert_eq!(seen, [(1, 0), (1, 0), (1, 1)]);
}

#[test]
fn what_loops_inside_an_entering_element_starts_when_it_is_first_seen() {
    let bytes = page(include_str!("fixtures/display-entering-loop.txt"));
    let mut shown = Shown::open(&bytes);
    shown.present(1.0);
    shown.session.step(&[Event::Handler("show", &[])]).unwrap();
    let moved = [1.0, 1.1, 1.2, 1.3].map(|now| {
        shown.present(now);
        let commands = &shown.display.drawing().unwrap().commands;
        let shifts = commands.iter().filter_map(|command| match command.step {
            Step::Group { effect: Effect::Transform(by), .. } => Some(by.tx.abs().round()),
            _ => None,
        });
        shifts.sum::<f64>()
    });
    assert_eq!(moved, [0.0, 0.0, 10.0, 20.0]);
}
