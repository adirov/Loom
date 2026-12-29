#![forbid(unsafe_code)]
use loom_runtime::{
    access::AccessHost,
    controls::{
        Point,
        batch::{Input as Touch, TimedInput},
    },
    host::Effect,
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    },
    model::{Frame, SlotId, Trust, Value},
    page::{Page, Surface},
    session::{Event, Input},
    values::Values,
};

const BOUND: &str = include_str!("fixtures/chart-input.txt");
const FREE: &str = include_str!("fixtures/chart-input-free.txt");
const SERIES: SlotId = SlotId(1);
const KIND: SlotId = SlotId(2);
const OPTIONS: SlotId = SlotId(3);
const RANGE: SlotId = SlotId(4);
const VISIBLE: SlotId = SlotId(5);
const BUSY: SlotId = SlotId(6);
const JOINED: Point = Point { x: 60., y: 313. };
const LEFT: Point = Point { x: 148., y: 313. };
const MIDDLE: Point = Point { x: 200., y: 100. };

struct Host;

impl AccessHost for Host {}
impl TextHost for Host {
    fn segment_width(&mut self, label: &str, _: f32) -> Option<f64> {
        Some(label.chars().count() as f64 * 8.)
    }

    fn weighted_width(&mut self, _: &str, _: f32, _: &str) -> Option<f64> {
        Some(60.)
    }

    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer { size: Size::default(), reusable: true }
    }

    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

fn bytes(source: &str) -> Vec<u8> {
    let hex = source.trim_end();
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
}

fn text(values: Values<'_>, value: Value) -> String {
    match value {
        Value::List(range) => {
            let items = values.list(range).unwrap().iter();
            format!("[{}]", items.map(|&v| text(values, v)).collect::<Vec<_>>().join(", "))
        }
        value => values.text(value).unwrap(),
    }
}

fn strip(fraction: f64) -> Point {
    Point { x: 16. + 368. * fraction, y: 274. }
}

struct Charts<'a> {
    page: Page<'a>,
    surface: Surface,
    calls: Vec<String>,
}

impl<'a> Charts<'a> {
    fn open(data: &'a [u8], state: &[(SlotId, Input<'_>)]) -> Self {
        let surface = Surface {
            viewport: Size { width: 400., height: 340. },
            accessibility: true,
            ..Surface::default()
        };
        let page = Page::open_bytes(data, Trust::App, state, &[], surface, &mut Host).unwrap();
        Self { page, surface, calls: Vec::new() }
    }

    fn hear(&mut self) {
        let shown = self.page.snapshot().unwrap();
        let values = shown.session.values();
        for effect in shown.session.effects() {
            if let Effect::Emit { name, args, .. } = effect {
                let args = args.iter().map(|&v| format!(" {}", text(values, v)));
                self.calls.push(values.string(*name).unwrap().to_owned() + &args.collect::<String>());
            }
        }
    }

    fn touch(&mut self, event: Touch<'_>) {
        let input = TimedInput { time: self.surface.now, event };
        self.page.step_inputs(&[], &[input], self.surface, &mut Host, |_, _, _| Default::default()).unwrap();
        self.hear();
    }

    fn down(&mut self, point: Point) {
        self.touch(Touch::ClickPress { point, clicks: 1 });
    }

    fn drag(&mut self, point: Point) {
        self.touch(Touch::MovePress { point, threshold: 4. });
    }

    fn up(&mut self, point: Point) {
        self.touch(Touch::Release { point, window_local: None, cancelled: false });
    }

    fn click(&mut self, point: Point) {
        self.down(point);
        self.up(point);
    }

    fn wait(&mut self, time: f64) {
        self.surface.now += time;
        self.page.step(&[], &[], self.surface, &mut Host).unwrap();
        self.hear();
    }

    fn set(&mut self, slot: SlotId, value: Input<'_>) {
        self.page.step(&[Event::Set(slot, value)], &[], self.surface, &mut Host).unwrap();
        self.hear();
    }

    fn bubble(&mut self, point: Point) -> Vec<String> {
        self.touch(Touch::Hover { point, leave_local: None, content_changed: false });
        let shown = self.page.snapshot().unwrap();
        let scene = shown.display.drawing().unwrap();
        let chart = scene.commands.iter().find_map(|c| c.chart(shown.session, shown.layout).unwrap()).unwrap();
        let bounds = Frame { x: 0., y: 0., width: 400., height: 250. };
        let overlay = chart.stroke_chart(bounds, 2., false).unwrap().unwrap().overlay.unwrap();
        overlay.tooltip.unwrap().tooltip.rows.into_iter().map(|row| row.label + " " + &row.value).collect()
    }

    fn state(&self, slot: SlotId) -> String {
        let shown = self.page.snapshot().unwrap();
        text(shown.session.values(), shown.session.state()[slot.0 as usize])
    }

    fn said(&self) -> String {
        let shown = self.page.snapshot().unwrap();
        shown.access.iter().find(|node| node.label == "Chart range").unwrap().value.clone().unwrap()
    }

    fn calls(&mut self) -> Vec<String> {
        std::mem::take(&mut self.calls)
    }
}

fn options<'a>(names: &[&'a str]) -> Vec<(&'a str, Input<'a>)> {
    let flags = names.iter().map(|&name| (name, Input::Bool(true)));
    [("minRange", Input::Double(0.1))].into_iter().chain(flags).collect()
}

const PART: [Input<'static>; 2] = [Input::Double(0.2), Input::Double(0.8)];

#[test]
fn the_strip_resizes_and_pans_the_range_and_tells_the_page() {
    let data = bytes(BOUND);
    for (from, through, expected) in [
        (0.8, vec![0.9], vec!["[0.2, 0.9]"]),
        (0.8, vec![0.9, 0.5, 0.], vec!["[0.2, 0.9]", "[0.2, 0.5]", "[0.2, 0.30000000000000004]"]),
        (0.2, vec![0.1], vec!["[0.1, 0.8]"]),
        (0.2, vec![0.1, 0.5, 1.], vec!["[0.1, 0.8]", "[0.5, 0.8]", "[0.7000000000000001, 0.8]"]),
        (0.5, vec![0.6], vec!["[0.30000000000000004, 0.9000000000000001]"]),
        (0.5, vec![1., 0.], vec!["[0.3999999999999999, 1]", "[0, 0.6000000000000001]"]),
    ] {
        let mut charts = Charts::open(&data, &[(RANGE, Input::List(&PART))]);
        charts.down(strip(from));
        assert!(charts.calls().is_empty());
        for (to, wanted) in through.iter().zip(&expected) {
            charts.drag(strip(*to));
            assert_eq!(charts.calls(), [format!("range {wanted}")]);
            assert_eq!(charts.state(RANGE), *wanted);
        }
        charts.up(strip(0.));
        charts.drag(strip(0.4));
        assert!(charts.calls().is_empty());
    }
}

#[test]
fn a_press_beside_the_window_moves_it_and_a_double_click_shows_everything() {
    let data = bytes(BOUND);
    let small = [Input::Double(0.6), Input::Double(0.8)];
    let mut charts = Charts::open(&data, &[(RANGE, Input::List(&small))]);
    charts.down(strip(0.25));
    assert_eq!(charts.calls(), ["range [0.14999999999999997, 0.35000000000000003]"]);
    charts.drag(strip(0.35));
    assert_eq!(charts.state(RANGE), "[0.24999999999999994, 0.45]");
    charts.up(strip(0.35));
    charts.calls();
    charts.touch(Touch::ClickPress { point: strip(0.35), clicks: 2 });
    assert_eq!(charts.calls(), ["range [0, 1]"]);
}

#[test]
fn a_disabled_strip_stays() {
    let data = bytes(BOUND);
    let mut charts = Charts::open(&data, &[(RANGE, Input::List(&PART)), (BUSY, Input::Bool(true))]);
    charts.down(strip(0.5));
    charts.drag(strip(0.6));
    assert_eq!(charts.state(RANGE), "[0.2, 0.8]");
    charts.up(strip(0.6));
    charts.set(BUSY, Input::Bool(false));
    charts.down(strip(0.5));
    charts.set(BUSY, Input::Bool(true));
    charts.drag(strip(0.6));
    assert!(charts.calls().is_empty());
}

#[test]
fn a_click_on_a_chip_hides_its_series_but_never_the_last() {
    let data = bytes(BOUND);
    let mut charts = Charts::open(&data, &[]);
    charts.click(JOINED);
    assert_eq!(charts.calls(), ["visible [y1]"]);
    assert_eq!(charts.state(VISIBLE), "[y1]");
    charts.click(LEFT);
    assert!(charts.calls().is_empty());
    charts.click(JOINED);
    assert_eq!(charts.calls(), ["visible [y0, y1]"]);
    charts.down(JOINED);
    charts.up(LEFT);
    charts.click(Point { x: 300., y: 313. });
    assert!(charts.calls().is_empty());
}

#[test]
fn the_bubble_names_the_series_instead_of_their_ids() {
    let data = bytes(BOUND);
    let mut charts = Charts::open(&data, &[]);
    assert_eq!(charts.bubble(MIDDLE), ["Joined 30", "Left 15"]);
    charts.click(JOINED);
    assert_eq!(charts.calls(), ["visible [y1]"]);
    assert_eq!(charts.bubble(MIDDLE), ["Left 15"]);
    let mut percent = Charts::open(&data, &[(KIND, Input::Text("percent"))]);
    assert_eq!(percent.bubble(MIDDLE), ["Joined 30", "Left 15"]);
    let mut pie = Charts::open(&data, &[(KIND, Input::Text("pie"))]);
    assert_eq!(pie.bubble(Point { x: 170., y: 130. }), ["Joined 150"]);
    assert_eq!(pie.bubble(Point { x: 230., y: 130. }), ["Left 75"]);
}

#[test]
fn a_hidden_series_stays_hidden_under_a_new_name() {
    let data = bytes(FREE);
    let mut charts = Charts::open(&data, &[]);
    charts.click(JOINED);
    assert_eq!(charts.calls(), ["visible [y1]"]);
    let values = [10., 20., 30., 40., 50.].map(Input::Double);
    let named = |id, name| [("id", Input::Text(id)), ("name", Input::Text(name)), ("values", Input::List(&values))];
    for (ids, seen) in [(["y0", "y1"], vec!["Gone 30"]), (["y2", "y1"], vec!["Came 30", "Gone 30"])] {
        let series = [named(ids[0], "Came"), named(ids[1], "Gone")];
        charts.set(SERIES, Input::List(&[Input::Record(&series[0]), Input::Record(&series[1])]));
        assert_eq!(charts.bubble(MIDDLE), seen);
    }
}

#[test]
fn a_held_chip_leaves_only_its_series_and_then_shows_all_again() {
    let data = bytes(BOUND);
    let mut charts = Charts::open(&data, &[]);
    for expected in ["visible [y1]", "visible [y0, y1]"] {
        charts.down(LEFT);
        assert!(charts.page.snapshot().unwrap().moves_on);
        charts.wait(0.39);
        assert!(charts.calls().is_empty());
        charts.drag(Point { x: LEFT.x + 6., y: LEFT.y + 4. });
        charts.wait(0.02);
        assert_eq!(charts.calls(), [expected]);
        charts.wait(1.);
        charts.up(LEFT);
        assert!(charts.calls().is_empty());
        for _ in 0..60 {
            charts.wait(0.05);
        }
        assert!(!charts.page.snapshot().unwrap().moves_on);
    }
    charts.down(LEFT);
    charts.drag(MIDDLE);
    charts.drag(LEFT);
    charts.wait(1.);
    assert!(charts.calls().is_empty());
    charts.up(LEFT);
    assert_eq!(charts.calls(), ["visible [y0]"]);
}

#[test]
fn a_click_on_a_plot_opens_its_day() {
    let data = bytes(BOUND);
    let zoomable = options(&["zoomable"]);
    let mut charts = Charts::open(&data, &[(OPTIONS, Input::Record(&zoomable))]);
    charts.click(MIDDLE);
    charts.click(Point { x: 384., y: 100. });
    assert_eq!(charts.calls(), ["zoom 1704240000 2", "zoom 1704412800 4"]);
    charts.down(MIDDLE);
    charts.drag(Point { x: 300., y: 100. });
    charts.drag(MIDDLE);
    charts.up(MIDDLE);
    assert!(charts.calls().is_empty());
    charts.set(KIND, Input::Text("bars"));
    for part in [0.1, 0.4, 0.6, 0.9] {
        charts.click(Point { x: 16. + 368. * (3. + part) / 5., y: 100. });
        assert_eq!(charts.calls(), ["zoom 1704326400 3"]);
    }
    charts.set(KIND, Input::Text("step"));
    charts.click(Point { x: 16. + 368. * 2.25 / 5., y: 100. });
    assert_eq!(charts.calls(), ["zoom 1704153600 1"]);
}

#[test]
fn a_click_the_chart_does_not_take_runs_its_tap() {
    let data = bytes(BOUND);
    for (names, kind, expected) in [
        (&[][..], "line", &["tapped"][..]),
        (&["zoomable", "loading"], "line", &["tapped"]),
        (&["zoomable", "zoomed"], "line", &["tapped"]),
        (&["zoomable"], "pie", &["tapped"]),
        (&["zoomToPie"], "percent", &[]),
    ] {
        let options = options(names);
        let state = [(OPTIONS, Input::Record(&options)), (KIND, Input::Text(kind))];
        let mut charts = Charts::open(&data, &state);
        charts.click(MIDDLE);
        assert_eq!(charts.calls(), expected, "{names:?} {kind}");
    }
}

#[test]
fn the_button_of_a_zoomed_chart_leads_back() {
    let data = bytes(BOUND);
    let zoomed = options(&["zoomed"]);
    let mut charts = Charts::open(&data, &[(OPTIONS, Input::Record(&zoomed))]);
    charts.click(Point { x: 24., y: 20. });
    charts.click(Point { x: 97., y: 20. });
    charts.click(Point { x: 99., y: 20. });
    assert_eq!(charts.calls(), ["zoomOut", "zoomOut", "tapped"]);
}

#[test]
fn charts_without_bindings_follow_their_strip_and_legend() {
    let data = bytes(FREE);
    let zoomable = options(&["zoomable"]);
    let mut charts = Charts::open(&data, &[(OPTIONS, Input::Record(&zoomable))]);
    let edge = Point { x: 384., y: 100. };
    charts.click(edge);
    assert_eq!(charts.calls(), ["zoom 1704412800 4"]);
    charts.down(strip(1.));
    charts.drag(strip(0.5));
    charts.up(strip(0.5));
    assert_eq!(charts.calls(), ["range [0, 0.5]"]);
    assert_eq!(charts.said(), "0%–50%");
    charts.click(edge);
    assert_eq!(charts.calls(), ["zoom 1704240000 2"]);
    charts.click(JOINED);
    assert_eq!(charts.calls(), ["visible [y1]"]);
    let shown = charts.page.snapshot().unwrap();
    let scene = shown.display.drawing().unwrap();
    let parts = scene.commands.iter().filter_map(|c| c.chart(shown.session, shown.layout).unwrap());
    let seen: Vec<_> = parts
        .map(|part| part.selection(&part.data(1000).unwrap()).unwrap())
        .map(|found| (found.range.lower, found.range.upper, found.visible))
        .collect();
    assert_eq!(seen, [
        (0., 0.5, vec![false, true]),
        (0., 0.5, vec![false, true]),
        (0., 1., vec![false, true]),
    ]);
    charts.set(SlotId(0), Input::List(&[Input::Double(1.), Input::Double(2.), Input::Double(3.)]));
    assert_eq!(charts.said(), "0%–100%");
    charts.click(LEFT);
    assert!(charts.calls().is_empty());
    charts.click(JOINED);
    assert_eq!(charts.calls(), ["visible [y0, y1]"]);
}
