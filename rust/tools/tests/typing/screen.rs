use loom_runtime::{
    identity::InstanceId,
    layout::tree::{Kind, NIL},
    model::{Frame, SlotId},
    session::{Event, Input, Instance},
};

use super::recording::quoted;
pub use super::recording::screen::Screen;

impl Screen {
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

    pub fn frame(&self, instance: u32) -> Frame {
        let layout = self.page.snapshot().unwrap().layout;
        let tree = &layout.layout.tree;
        let mut element = layout.element(instance as usize).unwrap();
        let mut frame = tree.n(element).frame;
        while tree.n(element).parent != NIL {
            element = tree.n(element).parent;
            let outer = tree.n(element).frame;
            (frame.x, frame.y) = (frame.x + outer.x, frame.y + outer.y);
        }
        frame
    }

    pub fn is_search(&self, instance: u32) -> bool {
        Kind::from_code(self.instance(instance).kind) == Some(Kind::SearchField)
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

    pub fn read_out(&self) -> Vec<(String, String)> {
        let nodes = self.page.snapshot().unwrap().access.iter();
        let named = nodes.filter_map(|node| Some((self.id(node.instance)?, node)));
        named
            .map(|(id, node)| {
                let text = node.value.as_ref().unwrap_or(&node.label);
                (format!("reads.{id}"), quoted(text))
            })
            .collect()
    }
}
