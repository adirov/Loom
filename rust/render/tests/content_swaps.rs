#![forbid(unsafe_code)]
use loom_compiler::{Options, libraries::Libraries};
use loom_runtime::{
    binary::DecodeProfile,
    display::{Grid, Op, Scene, Stage, Step},
    document::decode,
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{PageLayout, TextHost, TextItem},
        tree::Kind,
    },
    model::Trust,
    session::{Event, Session},
};

struct Lines;
impl TextHost for Lines {
    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        let width = item.text.len() as f64 * 8.;
        TextAnswer { size: Size { width, height: 16. }, reusable: true }
    }
    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

fn compiled(source: &str) -> Vec<u8> {
    let options = Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries: &Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap()
}

#[test]
fn leaving_content_is_measured_from_its_nearest_painted_layer() {
    let source = r##"
state above = 0
state label = "one"
on next() { above = 20; label = "two" }
VStack(spacing: 0, alignment: .leading) {
    Rect().frame(width: 10, height: above)
    ZStack(alignment: .topLeading) { Text(label).contentTransition("push") }.frame(width: 50, height: 30)
    ZStack(alignment: .topLeading) { Text(label).contentTransition("push") }.frame(width: 50, height: 30).background("#FF0000")
}.frame(width: 50, height: 100).justify(.start)
"##;
    let bytes = compiled(source);
    let mut session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let mut page = PageLayout::default();
    let size = Size { width: 50., height: 100. };
    let mut scene = Scene::default();
    let mut bases = Vec::new();
    for time in [0., 1.] {
        page.show(&mut session, &mut Lines, size).unwrap();
        page.scene_at(Stage::at(time), size, Grid::default(), &mut scene);
        bases.push(scene.swaps().iter().map(|swap| swap.base).collect::<Vec<_>>());
        session.step(&[Event::Handler("next", &[])]).unwrap();
    }
    assert!(scene.swaps().iter().all(|swap| swap.motion.is_some()));
    assert_eq!(bases, [[[0., 0.], [0., 30.]], [[0., 0.], [0., 50.]]]);
}

#[test]
fn a_text_that_fades_is_measured_from_the_same_layer_as_other_leaving_content() {
    let source = r##"
Scroll {
    VStack(spacing: 0, alignment: .leading) {
        Rect().frame(width: 10, height: 60)
        HStack { Text("one").contentTransition("push") }.padding(5)
        HStack { Text("two").contentTransition("push") }.padding(5).background("#FF0000")
        Rect().frame(width: 10, height: 200)
    }
}.frame(width: 50, height: 100)
"##;
    let bytes = compiled(source);
    let mut session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let mut page = PageLayout::default();
    let size = Size { width: 50., height: 100. };
    let mut scene = Scene::default();
    page.show(&mut session, &mut Lines, size).unwrap();
    let scroll = (0..page.layout.tree.nodes.len() as u32).find(|&e| page.layout.tree.n(e).kind == Kind::Scroll).unwrap();
    for (offset, tops) in [(0., [0., 86.]), (30., [-30., 56.])] {
        page.scroll_by(scroll, offset);
        page.scene_at(Stage::at(offset), size, Grid::default(), &mut scene);
        assert_eq!(scene.swaps().len(), 2);
        for (swap, top) in scene.swaps().iter().zip(tops) {
            let element = scene.commands[swap.range.start as usize].element;
            assert_eq!(page.content_base(element), swap.base);
            assert_eq!(swap.base, [0., top]);
        }
    }
}

#[test]
fn a_text_leaves_from_where_its_moved_row_was_last_shown() {
    let source = r##"
state above = 40
state tint = "#00FF00"
state label = "11"
on lift() { above = above - 20 }
on repaint() { above = above - 20; tint = "#0000FF" }
on next() { label = "22" }
component Row() {
    HStack(spacing: 0) { Rect().frame(width: 10, height: 16).background(tint); content }.frame(width: 50, height: 20)
}
VStack(spacing: 0, alignment: .leading) {
    Rect().frame(width: 10, height: above)
    Row { Text(label).contentTransition("push") }
    Row { Text(label).contentTransition("fade") }
    Row { Text(label) }
    Row { Text(label).counter() }
    ZStack { Row { Text(label).contentTransition("push") } }.background("#FF0000")
}.frame(width: 50, height: 160).justify(.start)
"##;
    let options = Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries: &Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    let bytes = loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap();
    let size = Size { width: 50., height: 160. };
    for moves in [&["lift"][..], &["repaint"], &["lift", "lift"], &["repaint", "lift"], &["lift", "repaint"]] {
        let mut session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let (mut page, mut scene, mut above) = (PageLayout::default(), Scene::default(), 40.);
        for (at, &step) in [""].iter().chain(moves).chain(&["next"]).enumerate() {
            let label = format!("{step} at {at} of {moves:?}");
            if !step.is_empty() {
                session.step(&[Event::Handler(step, &[])]).unwrap();
            }
            page.show(&mut session, &mut Lines, size).unwrap();
            page.scene_at(Stage::at(at as f64), size, Grid::default(), &mut scene);
            if matches!(step, "lift" | "repaint") {
                above -= 20.;
                assert_eq!(scene.kept_commands() > 0, step == "lift", "{label}");
            }
            let bases: Vec<_> = scene.swaps().iter().map(|swap| swap.base).collect();
            assert_eq!(bases, [[0., 0.], [0., 0.], [0., above + 80.]], "{label}");
            assert!(scene.swaps().iter().all(|swap| swap.motion.is_some() == (step == "next")), "{label}");
            let bars: Vec<_> = scene.commands.iter().filter_map(|command| match command.step {
                Step::Fill { shell, .. } if shell.frame.width == 10. && shell.frame.height == 16. => Some(shell.frame.y),
                _ => None,
            }).collect();
            let texts: Vec<_> = scene.commands.iter().filter_map(|command| match command.step {
                Step::Content(Op::Text { frame, .. }) => Some(frame.y),
                _ => None,
            }).collect();
            assert_eq!(bars, [0., 20., 40., 60., 80.].map(|y| above + y + 2.), "{label}");
            assert_eq!(texts, bars, "{label}");
        }
    }
}

#[test]
fn a_child_that_stays_is_measured_with_the_place_of_its_container() {
    let source = r##"
state tall = true
on next() { tall = false }
ZStack {
    ZStack {
        Rect().fill("#FFFFFF").frame(width: 10, height: 10)
        if tall { Rect().fill("#FF0000").frame(width: 30, height: 40) } else { Rect().fill("#0000FF").frame(width: 30, height: 20) }
    }.background("#00FF00").opacity(0.5).contentTransition("fade")
}.frame(width: 60, height: 100)
"##;
    let bytes = compiled(source);
    let mut session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let mut page = PageLayout::default();
    let size = Size { width: 60., height: 100. };
    let mut scene = Scene::default();
    for (time, card) in [(0., [15., 30., 30., 40.]), (1., [15., 40., 30., 20.])] {
        page.show(&mut session, &mut Lines, size).unwrap();
        page.scene_at(Stage::at(time), size, Grid::default(), &mut scene);
        let swap = scene.swaps()[0];
        let frame = swap.shell.frame;
        assert_eq!(([frame.x, frame.y, frame.width, frame.height], swap.live), (card, true));
        assert_eq!(swap.motion.is_some(), time > 0.);
        let stays = scene.swap_parts()[0];
        assert_eq!([swap.base[0] + stays.place[0], swap.base[1] + stays.place[1]], [25., 45.]);
        assert_eq!(stays.shown, stays.place);
        session.step(&[Event::Handler("next", &[])]).unwrap();
    }
}
