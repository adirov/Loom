use loom_runtime::{
    access::AccessHost,
    controls::batch::{Input as PageInput, TimedInput},
    host::Effect,
    identity::InstanceId,
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    },
    model::{SlotId, Trust, Value},
    page::{Page, Surface},
    session::{EvaluatedProperty, Event, Input, Instance, Session},
};

use super::recording::{number, quoted};

pub const ID: u16 = 48;

struct Host;

impl AccessHost for Host {}
impl TextHost for Host {
    fn text(&mut self, item: TextItem<'_>, max_width: f64) -> TextAnswer {
        let width = item.text.chars().count() as f64 * 8.;
        let lines = (width / max_width.max(8.)).ceil().max(1.);
        TextAnswer {
            size: Size {
                width: width.min(max_width),
                height: lines * 16.,
            },
            reusable: true,
        }
    }
    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

pub struct Screen {
    page: Page<'static>,
    surface: Surface,
    pub happened: Vec<String>,
}

fn shown(session: &Session<'_>, value: Value) -> String {
    match value {
        Value::String(text) => quoted(session.values().string(text).unwrap()),
        Value::Double(value) => number(value),
        value => session.values().text(value).unwrap(),
    }
}

impl Screen {
    pub fn open(page: &[u8], width: f64, height: f64, now: f64) -> Self {
        let surface = Surface {
            viewport: Size { width, height },
            accessibility: true,
            now,
            ..Surface::default()
        };
        Self {
            page: Page::open_owned(page, Trust::App, &[], &[], surface, &mut Host).unwrap(),
            surface,
            happened: Vec::new(),
        }
    }

    fn session(&self) -> &Session<'static> {
        self.page.snapshot().unwrap().session
    }

    fn collect(&mut self) {
        let view = self.page.snapshot().unwrap();
        for effect in view.session.effects() {
            if let Effect::Emit { name, args } = effect {
                let name = view.session.values().string(*name).unwrap();
                let words = args.iter().map(|value| shown(view.session, *value));
                let words: Vec<_> = std::iter::once(name.to_owned()).chain(words).collect();
                self.happened.push(words.join(" "));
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

    pub fn input(&mut self, event: PageInput<'_>) {
        let input = TimedInput {
            time: self.surface.now,
            event,
        };
        self.page
            .step_inputs(
                &[],
                &[input],
                self.surface,
                &mut Host,
                |_, _, _| unreachable!(),
            )
            .unwrap();
        self.collect();
    }

    pub fn activate(&mut self, instance: u32, property: u16, arguments: &[Input<'_>]) {
        if self
            .property(instance, property)
            .is_some_and(|p| p.action.is_some())
        {
            self.step(&[Event::ActivateWith {
                instance,
                property,
                arguments,
            }]);
        }
    }

    pub fn instance(&self, instance: u32) -> Instance {
        self.session().instances()[instance as usize]
    }

    pub fn find(&self, identity: InstanceId) -> Option<u32> {
        let found = self
            .session()
            .instances()
            .iter()
            .position(|node| node.identity == identity);
        found.map(|index| index as u32)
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

    pub fn integer(&self, instance: u32, key: u16) -> Option<i64> {
        self.session()
            .values()
            .integer(self.property(instance, key)?.value)
    }

    pub fn truth(&self, instance: u32, key: u16) -> bool {
        let value = self.property(instance, key).map(|p| p.value);
        value.is_some_and(|value| self.session().values().truth(value).unwrap())
    }

    pub fn binding(&self, instance: u32) -> Option<SlotId> {
        let session = self.session();
        let properties = session.instances()[instance as usize]
            .properties
            .slice(session.properties())?;
        properties.iter().find_map(|p| p.binding)
    }

    pub fn text(&self, slot: SlotId) -> String {
        let session = self.session();
        session
            .values()
            .text(session.state()[slot.0 as usize])
            .unwrap()
    }

    pub fn slot(&self, name: &str) -> SlotId {
        let session = self.session();
        let mut slots = session.document().slots.iter();
        let found = slots.position(|slot| session.values().string(slot.name).unwrap() == name);
        SlotId(found.unwrap() as u32)
    }

    pub fn read_out(&self) -> Vec<(String, String)> {
        let nodes = self.page.snapshot().unwrap().access.iter();
        let named = nodes.filter_map(|node| Some((self.string(node.instance, ID)?, node)));
        named
            .map(|(id, node)| {
                let text = node.value.as_ref().unwrap_or(&node.label);
                (format!("reads.{id}"), quoted(text))
            })
            .collect()
    }
}
