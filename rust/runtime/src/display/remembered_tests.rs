use super::{Remembered, View};
use crate::access::AccessHost;
use crate::binary::DecodeProfile;
use crate::display::{Grid, Scene, Stage};
use crate::document::decode;
use crate::identity::InstanceId;
use crate::layout::box_model::Size;
use crate::layout::engine::TextAnswer;
use crate::layout::page::{PageLayout, TextHost, TextItem};
use crate::layout::tree::Kind;
use crate::model::{SlotId, Trust};
use crate::page::{Page, Surface};
use crate::session::{Event, Input, Session};
use std::{collections::BTreeSet, sync::LazyLock};

const WINDOW: Size = Size { width: 160.0, height: 400.0 };
const TOP: SlotId = SlotId(0);
const ON: SlotId = SlotId(1);
const ROWS: SlotId = SlotId(2);
const SAID: SlotId = SlotId(3);

static PAGE: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let hex = include_str!("../../tests/fixtures/unseen-values.txt").trim();
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
});

struct Labels;

impl AccessHost for Labels {}

impl TextHost for Labels {
    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer { size: Size { width: item.text.len() as f64 * 7.0, height: 16.0 }, reusable: true }
    }

    fn image(&mut self, _: &str) -> Size {
        Size { width: 16.0, height: 16.0 }
    }
}

struct Shown {
    page: PageLayout,
    session: Session<'static>,
    scene: Scene,
}

impl Shown {
    fn open() -> Self {
        let session = Session::open(decode(&PAGE, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        Self { page: PageLayout::default(), session, scene: Scene::default() }
    }

    fn set(&mut self, slot: SlotId, value: Input<'_>) {
        self.session.step(&[Event::Set(slot, value)]).unwrap();
    }

    fn at(&mut self, time: f64) {
        self.scene.set_timer_wall(Some(100.0 + time));
        self.session.show(&mut self.page, &mut Labels, WINDOW).unwrap();
        self.page.scene_at(Stage::at(time), WINDOW, Grid::default(), &mut self.scene);
    }

    fn look(&self) -> String {
        format!("{:?}{:?}", self.scene.commands, self.scene.paths)
    }

    fn remembered(&self) -> usize {
        fn count<T>(of: &Remembered<T>) -> usize {
            of.0.len()
        }
        count(&self.scene.pies) + count(&self.scene.strips)
    }

    fn of_kind(&self, kind: Kind) -> Vec<u32> {
        let views = (0..self.session.instances().len()).filter_map(|i| self.page.element(i));
        views.filter(|&e| self.page.layout.n(e).kind == kind).collect()
    }
}

#[test]
fn a_view_that_changed_out_of_sight_moves_as_if_it_had_changed_on_its_return() {
    let (mut away, mut here) = (Shown::open(), Shown::open());
    away.at(1.0);
    here.at(1.0);
    away.set(TOP, Input::Double(1000.0));
    away.at(1.1);
    here.at(1.1);
    away.set(ON, Input::Bool(true));
    away.at(1.2);
    here.at(1.2);
    assert!(away.scene.commands.is_empty());
    away.set(TOP, Input::Double(0.0));
    here.set(ON, Input::Bool(true));
    let looks = [1.3, 1.35, 1.5, 3.0].map(|time| {
        away.at(time);
        here.at(time);
        assert_eq!(away.look(), here.look(), "{time}");
        away.look()
    });
    assert_ne!(looks[0], looks[3]);
}

#[test]
fn the_time_of_a_shader_goes_on_out_of_sight_and_a_named_clock_waits() {
    let mut shown = Shown::open();
    let mut seconds = |top, time| {
        shown.set(TOP, Input::Double(top));
        shown.at(time);
        shown.scene.shaders.iter().map(|shader| (shader.seconds * 100.0).round()).collect::<Vec<_>>()
    };
    assert_eq!(seconds(0.0, 1.0), [0.0, 0.0]);
    assert_eq!(seconds(0.0, 1.05), [5.0, 5.0]);
    assert_eq!([seconds(1000.0, 1.1), seconds(1000.0, 1.2)], [const { Vec::<f32>::new() }; 2]);
    assert_eq!(seconds(0.0, 1.3), [30.0, 5.0]);
    assert_eq!(seconds(0.0, 1.35), [35.0, 10.0]);
}

#[test]
fn a_timer_that_ran_out_runs_its_handler_only_once() {
    let mut surface = Surface { viewport: WINDOW, ..Surface::default() };
    let mut page = Page::open_bytes(&PAGE, Trust::App, &[], &[], surface, &mut Labels).unwrap();
    for top in [0.0, 0.0, 1000.0, 1000.0, 0.0, 0.0] {
        surface.now += 0.1;
        page.step(&[Event::Set(TOP, Input::Double(top))], &[], surface, &mut Labels).unwrap();
    }
    let session = page.snapshot().unwrap().session;
    assert_eq!(session.values().text(session.state()[SAID.0 as usize]).unwrap(), "halftimeout");
}

#[test]
fn a_list_remembers_only_the_rows_that_it_holds() {
    let mut shown = Shown::open();
    shown.at(1.0);
    assert_eq!(shown.remembered(), 2);
    shown.set(ROWS, Input::Bool(true));
    let mut seen = BTreeSet::new();
    for frame in 0..200 {
        shown.at(2.0 + f64::from(frame) / 60.0);
        let rows = shown.of_kind(Kind::PieChart);
        seen.extend(rows.iter().map(|&e| shown.page.identity(e).0));
        assert!((1..=2 * rows.len()).contains(&shown.remembered()), "{frame}");
        let list = shown.of_kind(Kind::Scroll)[0];
        shown.page.scroll_by(list, 40.0);
    }
    assert!(seen.len() >= 190, "{}", seen.len());
    shown.set(ROWS, Input::Bool(false));
    shown.at(9.0);
    shown.at(9.1);
    assert_eq!(shown.remembered(), 2);
}

#[test]
fn what_is_remembered_follows_a_view_to_a_new_element() {
    let id = InstanceId(7);
    let mut kept = Remembered::default();
    *kept.of(View { element: 1, id }) = 5;
    kept.begin(|_| false);
    assert_eq!(*kept.of(View { element: 2, id }), 5);
    kept.begin(|_| false);
    kept.begin(|view| view.element == 2);
    assert_eq!(kept.get(id), Some(&5));
    kept.begin(|_| false);
    assert_eq!(kept.get(id), None);
}
