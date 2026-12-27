use loom_motion::Rect;
use loom_runtime::{
    layout::{
        box_model::Size,
        page::PageLayout,
        request::{Aim, Anchor},
    },
    page::Scroll,
    session::Event,
};
use loom_tools::{
    Value,
    runner::values::{export, with_inputs},
};

use super::recording::screen::Host;
pub use super::recording::screen::Screen;

impl Screen {
    pub fn state(&self, name: &str) -> Value {
        let session = self.session();
        export(
            session.values(),
            session.state()[self.slot(name).0 as usize],
        )
        .unwrap()
    }

    pub fn set(&mut self, name: &str, value: &Value) {
        let slot = self.slot(name);
        with_inputs(&[value], |inputs| {
            self.step(&[Event::Set(slot, inputs[0])]);
            Ok(())
        })
        .unwrap();
    }

    pub fn tell(&mut self, handler: &str, value: &Value) {
        with_inputs(&[value], |inputs| {
            self.step(&[Event::Handler(handler, inputs)]);
            Ok(())
        })
        .unwrap();
    }

    pub fn settle(&mut self) {
        self.wait(self.surface.now + 1.);
    }

    pub fn resize(&mut self, width: f64, height: f64) {
        self.surface.viewport = Size { width, height };
        self.step(&[]);
    }

    pub fn lit(&self) -> Vec<String> {
        let nodes = 0..self.session().instances().len() as u32;
        let names = nodes.filter_map(|node| self.id(node));
        names
            .filter_map(|id| Some(id.strip_prefix("lit.")?.to_owned()))
            .collect()
    }

    pub fn frame(&self, id: &str) -> Option<Rect> {
        let layout = self.page.snapshot().unwrap().layout;
        let (tree, element) = (&layout.layout, layout.element(self.named(id)? as usize)?);
        let own = tree.n(element).frame;
        let mut frame = Rect::new(own.x, own.y, own.width, own.height);
        let mut host = tree.host(element);
        while let Some(outer) = host {
            let (at, offset) = (tree.n(outer).frame, tree.offset(outer));
            frame = frame.moved(at.x - offset.x, at.y - offset.y);
            host = tree.host(outer);
        }
        Some(frame)
    }

    pub fn offset(&self, id: &str) -> f64 {
        let layout = self.page.snapshot().unwrap().layout;
        let element = self
            .named(id)
            .and_then(|instance| layout.element(instance as usize));
        element.map_or(0., |element| layout.layout.offset(element).y)
    }

    pub fn reveal(&mut self, id: &str) {
        let layout = self.page.snapshot().unwrap().layout;
        let place = self
            .named(id)
            .and_then(|instance| layout.element(instance as usize))
            .and_then(|e| layout.destination(Aim::Anchor(Anchor::Center, 0.), e, None));
        let Some(place) = place else { return };
        let moved = Scroll {
            instance: layout.instance(place.scroll).unwrap(),
            distance: place.offset - layout.layout.offset(place.scroll).y,
        };
        self.page
            .step(&[], &[moved], self.surface, &mut Host)
            .unwrap();
    }

    pub fn natural(&self, width: f64) -> Size {
        let mut layout = PageLayout::default();
        layout.layout.right_to_left = self.surface.right_to_left;
        let offer = Size {
            width,
            height: f64::INFINITY,
        };
        layout.layout(self.session(), &mut Host, offer).unwrap();
        let frame = layout.layout.n(layout.root()).frame;
        Size {
            width: frame.width,
            height: frame.height,
        }
    }
}
