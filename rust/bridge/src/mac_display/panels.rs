use super::{Node, Presenter, Sink, Style, Tree, is_root, send, send_style};
use loom_render::{list::Error, scene_pictures::PanelTexture};
use loom_runtime::{
    display::{Display, Grid, Step},
    layout::tree::Kind,
    page::Snapshot,
};
use std::{collections::BTreeMap, sync::Mutex};

#[derive(Default)]
pub(super) struct Panels {
    items: BTreeMap<u64, Panel>,
    pixels: usize,
}

struct Target {
    size: [usize; 2],
    image: Mutex<Option<PanelTexture>>,
}

#[derive(Default)]
struct Panel {
    latest: Option<PanelTexture>,
    nodes: Vec<(u64, Node)>,
    wanted: Option<Tree>,
    at: [f64; 3],
    request: Option<u64>,
    seen: bool,
}

impl Drop for Panel {
    fn drop(&mut self) {
        if let Some(id) = self.request {
            crate::free(id);
        }
    }
}

pub(crate) fn deliver(id: u64, width: usize, height: usize, data: &[u8]) -> bool {
    let Some(target) = crate::find::<Target>(id) else {
        return false;
    };
    if target.size != [width, height]
        || width > 2048
        || height > 2048
        || width * height * 4 != data.len()
    {
        return false;
    }
    let Ok(mut slot) = target.image.try_lock() else {
        return false;
    };
    if slot.is_some() {
        return false;
    }
    *slot = PanelTexture::new(width, height, data.to_vec()).ok();
    slot.is_some()
}

impl Panels {
    pub fn begin(&mut self) {
        self.pixels = 0;
        for panel in self.items.values_mut() {
            panel.seen = false;
        }
    }

    pub fn texture(
        &mut self,
        s: &Snapshot<'_, '_>,
        instance: usize,
        scale: f64,
    ) -> Result<Option<PanelTexture>, Error> {
        let Some(element) = s.session.instances().get(instance) else {
            return Ok(None);
        };
        if self.items.len() >= 64 && !self.items.contains_key(&element.identity.0) {
            return Ok(None);
        }
        let grid = Grid {
            factor: 1.,
            backing: scale,
        };
        let Some(display) = Display::panel(s.layout, instance, grid) else {
            return Ok(None);
        };
        let Some((size, _)) = display.surface() else {
            return Ok(None);
        };
        let w = (size.width * scale).ceil() as usize;
        let h = (size.height * scale).ceil() as usize;
        if !scale.is_finite()
            || scale <= 0.
            || w == 0
            || h == 0
            || w > 2048
            || h > 2048
            || self.pixels + w * h > 4 << 20
        {
            return Ok(None);
        }
        let Some(scene) = display.drawing() else {
            return Ok(None);
        };
        if scene.guarded
            || scene.commands.iter().any(|c| {
                matches!(
                    c.step,
                    Step::Control {
                        kind: Kind::Scene3D,
                        ..
                    }
                )
            })
        {
            return Ok(None);
        }
        self.pixels += w * h;
        let panel = self.items.entry(element.identity.0).or_default();
        panel.seen = true;
        if let Some(id) = panel.request {
            let result = crate::find::<Target>(id).and_then(|t| t.image.try_lock().ok()?.take());
            if let Some(image) = result {
                panel.latest = Some(image);
                panel.request = None;
                crate::free(id);
            } else {
                return Ok(panel.latest.clone());
            }
        }
        let mut nested = Presenter::default();
        nested.in_panel = true;
        if let Some(tree) = nested.collect(
            Snapshot {
                display: &display,
                ..*s
            },
            scale,
            &mut None,
        ) && (panel.nodes != tree.nodes || panel.at != [w as f64, h as f64, scale])
        {
            panel.at = [w as f64, h as f64, scale];
            panel.wanted = Some(tree);
        }
        Ok(panel.latest.clone())
    }

    pub fn submit(&mut self, ctx: usize, sink: Sink) {
        self.items.retain(|_, p| p.seen);
        for panel in self.items.values_mut() {
            let Some(tree) = panel.wanted.take() else {
                continue;
            };
            let [w, h, scale] = panel.at;
            let target = crate::keep(
                |_| 0,
                || {
                    Some(Target {
                        size: [w as usize, h as usize],
                        image: Mutex::new(None),
                    })
                },
            );
            let id = target.id;
            let mut style = Style::default();
            style.args[..3].copy_from_slice(&[w, h, scale]);
            if !send_style(sink, ctx, 23, id, &style) {
                crate::free(id);
                continue;
            }
            let empty = Node::default();
            if !tree
                .nodes
                .iter()
                .filter(|(id, _)| !is_root(*id))
                .all(|(id, n)| send(sink, ctx, 0, *id, n))
            {
                send(sink, ctx, 6, 0, &empty);
                send_style(sink, ctx, 25, id, &style);
                crate::free(id);
                continue;
            }
            send(sink, ctx, 1, 0, &empty);
            for (id, n) in &tree.nodes {
                if !is_root(*id) {
                    send(sink, ctx, 2, *id, n);
                }
            }
            for (id, n) in &tree.nodes {
                if !n.children.is_empty() {
                    send(sink, ctx, 3, *id, n);
                }
            }
            send(sink, ctx, 5, 0, &empty);
            send_style(sink, ctx, 24, id, &style);
            panel.nodes = tree.nodes;
            panel.request = Some(id);
        }
    }
}

#[test]
fn panel_contents_are_collected_as_their_own_display_and_retire_with_the_scene() {
    let id = crate::page::motion_tests::test_page(
        r##"
Scene3D(shadows: false) {
    Panel3D(.texture, width: 2) {
        Rect().fill("#ee4411").frame(width: 40, height: 40)
    }.frame(width: 40, height: 40).material(.unlit)
}.frame(width: 120, height: 120)
"##,
    );
    crate::with_page_snapshot(id, |s| {
        let mut presenter = Presenter::default();
        presenter.files.enabled = true;
        presenter.collect(s, 1., &mut None).unwrap();
        assert_eq!(presenter.panels.items.len(), 1);
        let panel = presenter.panels.items.values().next().unwrap();
        assert!(
            panel
                .wanted
                .as_ref()
                .unwrap()
                .nodes
                .iter()
                .any(|(key, _)| !is_root(*key))
        );
        assert!(presenter.panels.pixels > 0);
        presenter.panels.begin();
        presenter.panels.submit(0, ignore);
        assert!(presenter.panels.items.is_empty());
    })
    .unwrap();
    assert!(crate::free(id));
}

#[cfg(test)]
extern "C" fn ignore(
    _: usize,
    _: u32,
    _: u64,
    _: u64,
    _: u32,
    _: &Style,
    _: *const u8,
    _: usize,
    _: *const u64,
    _: usize,
) -> bool {
    true
}
