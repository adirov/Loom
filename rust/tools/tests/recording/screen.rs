use loom_runtime::{
    access::AccessHost,
    controls::batch::{Change, Input as PageInput, TimedInput},
    host::Effect,
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    },
    model::{SlotId, Trust},
    page::{Page, Surface},
    session::{EvaluatedProperty, Event, Session},
};
use loom_tools::{Value, runner::values::export};

const ID: u16 = 48;

pub struct Host;

impl AccessHost for Host {}
impl TextHost for Host {
    fn text(&mut self, item: TextItem<'_>, max_width: f64) -> TextAnswer {
        let widths = item
            .text
            .split('\n')
            .map(|line| line.chars().count() as f64 * 8.);
        let (width, mut lines) = widths.fold((0_f64, 0.), |(widest, lines), width| {
            (
                widest.max(width),
                lines + (width / max_width.max(8.)).ceil().max(1.),
            )
        });
        if item.line_limit > 0 {
            lines = lines.min(item.line_limit as f64);
        }
        TextAnswer {
            size: Size {
                width: width.min(max_width),
                height: lines * 16.,
            },
            reusable: true,
        }
    }
    fn field_prompt(
        &mut self,
        item: TextItem<'_>,
        width: f64,
        _: &Session<'_>,
        _: &[EvaluatedProperty],
    ) -> Option<TextAnswer> {
        Some(self.text(item, width))
    }
    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

pub struct Screen {
    pub page: Page<'static>,
    pub surface: Surface,
    pub calls: Vec<(String, Vec<Value>)>,
}

impl Screen {
    pub fn open(page: &[u8], surface: Surface) -> Self {
        Self {
            page: Page::open_owned(page, Trust::App, &[], &[], surface, &mut Host).unwrap(),
            surface,
            calls: Vec::new(),
        }
    }

    pub fn session(&self) -> &Session<'static> {
        self.page.snapshot().unwrap().session
    }

    pub(crate) fn collect(&mut self) {
        let session = self.page.snapshot().unwrap().session;
        let values = session.values();
        for effect in session.effects() {
            if let Effect::Emit { name, args, .. } = effect {
                let name = values.string(*name).unwrap().to_owned();
                let args = args.iter().map(|value| export(values, *value).unwrap());
                self.calls.push((name, args.collect()));
            }
        }
    }

    pub fn step(&mut self, events: &[Event<'_>]) {
        self.page
            .step(events, &[], self.surface, &mut Host)
            .unwrap();
        self.collect();
    }

    pub fn wait(&mut self, now: f64) {
        self.surface.now = now;
        self.step(&[]);
    }

    pub fn input(&mut self, event: PageInput<'_>) -> Option<Option<u32>> {
        self.inputs(&[event])
    }

    pub fn inputs(&mut self, events: &[PageInput<'_>]) -> Option<Option<u32>> {
        let time = self.surface.now;
        let inputs: Vec<_> = events
            .iter()
            .map(|&event| TimedInput { time, event })
            .collect();
        let tap = |_, _, _| Default::default();
        let (_, changes) = self
            .page
            .step_inputs(&[], &inputs, self.surface, &mut Host, tap)
            .unwrap();
        let focus = changes.iter().rev().find_map(|change| match change {
            Change::Focus(next) => Some(*next),
            _ => None,
        });
        self.collect();
        focus
    }

    pub fn named(&self, id: &str) -> Option<u32> {
        let nodes = 0..self.session().instances().len() as u32;
        nodes
            .into_iter()
            .find(|node| self.string(*node, ID).as_deref() == Some(id))
    }

    pub fn property(&self, instance: u32, key: u16) -> Option<EvaluatedProperty> {
        let session = self.session();
        let properties = session.instances()[instance as usize]
            .properties
            .slice(session.properties())?;
        properties.iter().rfind(|p| p.key == key).copied()
    }

    pub fn string(&self, instance: u32, key: u16) -> Option<String> {
        let value = self.property(instance, key)?.value;
        Some(self.session().values().text(value).unwrap())
    }

    pub fn id(&self, instance: u32) -> Option<String> {
        self.string(instance, ID)
    }

    pub fn slot(&self, name: &str) -> SlotId {
        let session = self.session();
        let mut slots = session.document().slots.iter();
        let found = slots.position(|slot| session.values().string(slot.name).unwrap() == name);
        SlotId(found.unwrap() as u32)
    }
}
