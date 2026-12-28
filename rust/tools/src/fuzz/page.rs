use super::{Rng, vm::random_value};
use crate::runner::values::with_inputs;
use loom_compiler::PropKey;
use loom_runtime::{
    access::AccessHost,
    layout::{box_model::Size, engine::TextAnswer, page::{TextHost, TextItem}},
    model::{ActionId, SlotId, Trust},
    page::{Page, Scroll, Surface},
    session::Event,
};

struct Host;

impl AccessHost for Host {}

impl TextHost for Host {
    fn text(&mut self, item: TextItem<'_>, width: f64) -> TextAnswer {
        let natural = item.text.chars().count() as f64 * 7.8;
        let lines = if width > 0. { (natural / width).ceil().max(1.) } else { 1. };
        TextAnswer { size: Size { width: natural.min(width.max(0.)), height: lines * 16.25 }, reusable: true }
    }

    fn image(&mut self, _: &str) -> Size {
        Size { width: 20., height: 20. }
    }
}

pub(super) fn exercise(bytes: &[u8], trust: Trust, rng: &mut Rng) {
    let mut surface = Surface { viewport: Size { width: 320., height: 480. }, ..Surface::default() };
    let Ok(mut page) = Page::open_bytes(bytes, trust, &[], &[], surface, &mut Host) else { return };
    for _ in 0..4 + rng.below(12) {
        let Ok(view) = page.snapshot() else { break };
        let session = view.session;
        let doc = session.document();
        let op = rng.below(7);
        let count = match op {
            0 | 4 => 1,
            1 | 2 => rng.below(3),
            _ => 0,
        };
        let values: Vec<_> = (0..count).map(|_| random_value(rng, if op == 0 { 2 } else { 1 })).collect();
        let handler = if op == 2 && !doc.handlers.is_empty() {
            doc.constants.string(doc.handlers[rng.below(doc.handlers.len())].name).map(str::to_owned)
        } else {
            None
        };
        let slots = doc.slots.len();
        let actions = doc.program.actions.len();
        let mut taps = Vec::new();
        if op == 4 {
            for (i, instance) in session.instances().iter().enumerate() {
                let props = instance.properties.slice(session.properties()).unwrap_or_default();
                if let Some(prop) = props.iter().find(|p| {
                    p.action.is_some() && (p.key == PropKey::OnTap as u16 || p.key == PropKey::OnChange as u16)
                }) {
                    taps.push((i as u32, prop.key));
                }
            }
        }
        let mut scroll = None;
        if op == 3 {
            let sizes = [(0., 0.), (1., 1.), (320., 480.), (2400., 300.), (37.5, 999.25), (90., 4000.)];
            let (width, height) = sizes[rng.below(sizes.len())];
            surface.viewport = Size { width, height };
        } else if op == 5 && let Some(instance) = page.scroll_instance(None) {
            scroll = Some(Scroll { instance, distance: [0., 40., 5000., -30., 1e6][rng.below(5)] });
        }
        surface.now += 1. / 60.;
        let result = with_inputs(&values.iter().collect::<Vec<_>>(), |arguments| {
            let event = match op {
                0 if slots > 0 => Some(Event::Set(SlotId(rng.below(slots) as u32), arguments[0])),
                1 if actions > 0 => Some(Event::Action(ActionId(rng.below(actions) as u32), arguments)),
                2 => handler.as_deref().map(|name| Event::Handler(name, arguments)),
                4 if !taps.is_empty() => {
                    let (instance, property) = taps[rng.below(taps.len())];
                    Some(Event::ActivateWith { instance, property, arguments })
                }
                _ => None,
            };
            Ok(page.step(event.as_slice(), scroll.as_slice(), surface, &mut Host).is_ok())
        });
        if result != Ok(true) {
            break;
        }
    }
}
