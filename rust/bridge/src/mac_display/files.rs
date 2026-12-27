use super::{Node, Sink, keep, send};
use loom_render::scene_pictures::{
    DocumentScene, ModelLibrary, ModelResource, PanelTexture, ScenePictures, Trust,
};
use loom_runtime::layout::tree::Kind;
use loom_runtime::page::Snapshot;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

enum Asset {
    Model(Arc<ModelResource>),
    Sprite(PanelTexture),
}

struct Request {
    model: bool,
    trust: Trust,
    item: Mutex<Option<Asset>>,
    left: Arc<Mutex<usize>>,
}

pub(crate) fn deliver(id: u64, width: usize, height: usize, data: &[u8]) -> bool {
    let Some(request) = crate::find::<Request>(id) else {
        return false;
    };
    let Ok(mut item) = request.item.try_lock() else {
        return false;
    };
    let Ok(mut left) = request.left.lock() else {
        return false;
    };
    if item.is_some() || data.is_empty() || data.len() > *left {
        return false;
    }
    if request.model {
        if width != 0 || height != 0 {
            return false;
        }
        let Ok(model) = ModelLibrary::default().asset("", None, Some(data), request.trust) else {
            return false;
        };
        let cost = model.byte_cost().max(data.len());
        if cost > *left {
            return false;
        }
        *left -= cost;
        *item = Some(Asset::Model(model));
    } else {
        if width == 0
            || height == 0
            || width > 2048
            || height > 2048
            || width * height * 4 != data.len()
        {
            return false;
        }
        let cost = data.len() * 2;
        if cost > *left {
            return false;
        }
        let Ok(sprite) = PanelTexture::sprite(width, height, data.to_vec()) else {
            return false;
        };
        *left -= cost;
        *item = Some(Asset::Sprite(sprite));
    }
    true
}

struct Ticket(u64);
impl Drop for Ticket {
    fn drop(&mut self) {
        crate::free(self.0);
    }
}

#[derive(Default)]
pub(super) struct Files {
    session: Option<u64>,
    pub enabled: bool,
    tickets: HashMap<(bool, String), Option<Ticket>>,
    left: Arc<Mutex<usize>>,
    pub sprites: HashMap<String, PanelTexture>,
}

impl Files {
    pub fn prepare(
        &mut self,
        s: &Snapshot<'_, '_>,
        pictures: &mut ScenePictures,
        ctx: usize,
        sink: Sink,
    ) {
        let trust = match s.session.trust() {
            loom_runtime::model::Trust::App => Trust::App,
            loom_runtime::model::Trust::User => Trust::User,
            loom_runtime::model::Trust::Untrusted => Trust::Untrusted,
        };
        if self.session != Some(s.session_id) {
            pictures.models.clear();
            *self = Self {
                session: Some(s.session_id),
                enabled: s
                    .session
                    .document()
                    .tree
                    .nodes
                    .iter()
                    .any(|node| node.kind == Kind::Scene3D as u8)
                    && send(sink, ctx, 20, 0, &Node::default()),
                left: Arc::new(Mutex::new(trust.payload_limits().payload_bytes)),
                ..Self::default()
            };
        }
        if !self.enabled {
            return;
        }
        DocumentScene::visit_files(s.session, |name, model| {
            if !model && !matches!(trust, Trust::App)
                || name.is_empty()
                || name.len() > 800
                || self.tickets.len() >= 64
                || self.tickets.contains_key(&(model, name.to_owned()))
            {
                return;
            }
            let ticket = Ticket(
                keep(
                    |_| 0,
                    || {
                        Some(Request {
                            model,
                            trust,
                            left: self.left.clone(),
                            item: Mutex::new(None),
                        })
                    },
                )
                .id,
            );
            let node = Node {
                name: name.to_owned(),
                ..Node::default()
            };
            if send(sink, ctx, if model { 21 } else { 22 }, ticket.0, &node) {
                self.tickets.insert((model, node.name), Some(ticket));
            }
        });
        for ((_, name), ticket) in &mut self.tickets {
            let Some(request) = ticket.as_ref().and_then(|t| crate::find::<Request>(t.0)) else {
                continue;
            };
            let Some(asset) = request
                .item
                .try_lock()
                .ok()
                .and_then(|mut item| item.take())
            else {
                continue;
            };
            match asset {
                Asset::Model(model) => pictures.models.push((name.clone(), model)),
                Asset::Sprite(sprite) => {
                    self.sprites.insert(name.clone(), sprite);
                }
            }
            *ticket = None;
        }
    }
}

#[test]
fn only_live_requests_can_consume_the_scene_budget() {
    let left = Arc::new(Mutex::new(8));
    let ticket = Ticket(
        keep(
            |_| 0,
            || {
                Some(Request {
                    model: false,
                    trust: Trust::App,
                    item: Mutex::new(None),
                    left: left.clone(),
                })
            },
        )
        .id,
    );
    let id = ticket.0;
    assert!(!deliver(id, usize::MAX, 1, &[255; 4]));
    assert!(!deliver(id, 2, 1, &[255; 4]));
    assert!(!deliver(id, 2, 1, &[255; 8]));
    assert!(deliver(id, 1, 1, &[255; 4]));
    assert!(!deliver(id, 1, 1, &[255; 4]));
    assert_eq!(*left.lock().unwrap(), 0);
    drop(ticket);
    assert!(crate::find::<Request>(id).is_none());
    assert!(!deliver(id, 1, 1, &[255; 4]));
}
