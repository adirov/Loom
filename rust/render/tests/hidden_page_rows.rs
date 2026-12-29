#![forbid(unsafe_code)]
use loom_compiler::libraries::Libraries;
use loom_runtime::{
    access::AccessHost,
    display::HostWallpaper,
    layout::{box_model::Size, engine::TextAnswer, page::{TextHost, TextItem}, tree::{Kind, NIL}},
    model::{SlotId, Trust},
    page::{Page, Scroll, Surface},
    session::{Event, Input, ListOp},
};

const PAGE: &str = "state rows = []
state page = 0
Pager(selection: $page) {
    ScrollView { List(spacing: 2) { for row in rows key row.id {
        HStack(spacing: 0) { Rect().frame(width: 10 + row.id, height: row.height).background(.red); Spacer() }
    } } }
    Rect()
}.frame(width: 300, height: 400)";

struct Host;

impl AccessHost for Host {}
impl TextHost for Host {
    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer { size: Size::default(), reusable: true }
    }

    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

enum Edit {
    Lift(i64),
    Insert(i64, i64),
    Remove(i64),
}

struct Screen {
    page: Page<'static>,
    surface: Surface,
}

impl Screen {
    fn open() -> Self {
        let options = loom_compiler::Options {
            trust: loom_compiler::Trust::App,
            prelude: None,
            libraries: &Libraries::standard(),
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        };
        let document = loom_compiler::compile(PAGE, &options).unwrap().document.encoded().unwrap();
        let surface = Surface { viewport: Size { width: 300., height: 400. }, now: 1., ..Default::default() };
        let page = Page::open_hosted_with_environment(
            &document, Trust::App, &[], &[], Default::default(), surface, None, (HostWallpaper::Plain, 0), &mut Host,
        )
        .unwrap();
        let mut screen = Self { page, surface };
        let rows: Vec<_> = (0..60).map(row).collect();
        let rows: Vec<_> = rows.iter().map(|row| Input::Record(row)).collect();
        screen.step(&[Event::Set(SlotId(0), Input::List(&rows))], &[]);
        screen
    }

    fn step(&mut self, events: &[Event<'_>], scrolls: &[Scroll]) {
        self.surface.now += 1.;
        self.page.step(events, scrolls, self.surface, &mut Host).unwrap();
        self.surface.now += 1.;
        self.page.step(&[], &[], self.surface, &mut Host).unwrap();
    }

    fn turn(&mut self, page: i64) {
        self.step(&[Event::Set(SlotId(1), Input::Int(page))], &[]);
    }

    fn scroll(&mut self, distance: f64) {
        let instance = self.list().0 as u32;
        self.step(&[], &[Scroll { instance, distance }]);
    }

    fn edit(&mut self, edit: &Edit) {
        let record;
        let op = match *edit {
            Edit::Lift(id) => ListOp::Move { key: Input::Int(id), to: 0, from: None },
            Edit::Remove(id) => ListOp::Remove { key: Input::Int(id), at: None },
            Edit::Insert(id, at) => {
                record = row(id);
                ListOp::Insert { at, record: Input::Record(&record) }
            }
        };
        self.step(&[Event::ListOps { slot: SlotId(0), field: None, generation: None, ops: &[op] }], &[]);
    }

    fn list(&self) -> (usize, u32) {
        let shown = self.page.snapshot().unwrap();
        let tree = &shown.layout.layout.tree;
        let views = (0..shown.session.instances().len()).filter_map(|at| Some((at, shown.layout.element(at)?)));
        views.into_iter().find(|&(_, view)| view != NIL && tree.n(view).kind == Kind::Scroll).unwrap()
    }

    fn rows(&self) -> Vec<(i64, f64)> {
        let shown = self.page.snapshot().unwrap();
        let tree = &shown.layout.layout.tree;
        let list = self.list().1;
        let mut rows = Vec::new();
        for at in 0..shown.session.instances().len() {
            let Some(view) = shown.layout.element(at).filter(|&view| view != NIL) else { continue };
            let (frame, mut top, mut node) = (tree.n(view).frame, -tree.offset(list).y, view);
            while node != NIL && node != list {
                top += tree.n(node).frame.y;
                node = tree.n(node).parent;
            }
            if tree.n(view).kind == Kind::Rect && node == list && top + frame.height > 0. && top < 400. {
                rows.push((frame.width as i64 - 10, top.round()));
            }
        }
        rows.sort_by(|a, b| a.1.total_cmp(&b.1));
        rows
    }
}

fn row(id: i64) -> [(&'static str, Input<'static>); 2] {
    [("height", Input::Int(30 + id * 37 % 90)), ("id", Input::Int(id))]
}

fn after(edits: &[Edit], scrolled: f64, hidden: bool) -> Vec<(i64, f64)> {
    let mut screen = Screen::open();
    screen.scroll(scrolled);
    if hidden {
        screen.turn(1);
    }
    for edit in edits {
        screen.edit(edit);
    }
    screen.turn(0);
    screen.rows()
}

#[test]
fn rows_that_change_on_a_hidden_page_stand_where_they_stand_on_a_shown_one() {
    use Edit::*;
    let changes: [(&str, f64, &[Edit]); 6] = [
        ("the first shown row goes to the top", 1500., &[Lift(20)]),
        ("two rows go to the top", 1500., &[Lift(40), Lift(20)]),
        ("rows come above and below", 1500., &[Insert(60, 13), Insert(61, 31)]),
        ("the first shown row is removed", 1500., &[Remove(20)]),
        ("rows come to a list at its start", 0., &[Insert(60, 0), Insert(61, 0)]),
        ("a row goes to the top of a list at its start", 0., &[Lift(9)]),
    ];
    let wrong: Vec<_> = changes
        .iter()
        .filter_map(|(name, scrolled, edits)| {
            let (shown, hidden) = (after(edits, *scrolled, false), after(edits, *scrolled, true));
            assert!(shown.len() > 3, "{name}: {shown:?}");
            (shown != hidden).then(|| format!("{name}\n shown  {shown:?}\n hidden {hidden:?}"))
        })
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
