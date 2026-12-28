use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

/// What `LoomLiveRevisions` keeps for one screen. The document itself belongs to the host; the registry
/// only needs its compiled bytes (to publish identical bytes once) and whether there is one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub compiled: Option<Vec<u8>>,
    pub retained: bool,
    pub revision: u64,
}

impl Snapshot {
    pub fn has_document(&self) -> bool {
        self.compiled.is_some() || self.retained
    }
}

type Handler = Rc<RefCell<dyn FnMut()>>;

#[derive(Default)]
struct State {
    snapshots: BTreeMap<String, Snapshot>,
    subscribers: BTreeMap<String, BTreeMap<u64, Handler>>,
    next_token: u64,
    revision: u64,
}

/// `LoomLiveRevisions`: the published documents by id and the subscribers waiting for them.
#[derive(Clone, Default)]
pub struct LiveRevisions {
    state: Rc<RefCell<State>>,
}

/// Dropping it unsubscribes.
pub struct Subscription {
    state: Rc<RefCell<State>>,
    id: String,
    token: u64,
}

impl Drop for Subscription {
    fn drop(&mut self) {
        let mut state = self.state.borrow_mut();
        if let Some(handlers) = state.subscribers.get_mut(&self.id) {
            handlers.remove(&self.token);
            if handlers.is_empty() {
                state.subscribers.remove(&self.id);
            }
        }
    }
}

impl LiveRevisions {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn snapshot(&self, id: &str) -> Option<Snapshot> {
        self.state.borrow().snapshots.get(id).cloned()
    }

    pub fn snapshot_ids(&self) -> BTreeSet<String> {
        self.state.borrow().snapshots.keys().cloned().collect()
    }

    pub fn observed_ids(&self) -> BTreeSet<String> {
        self.state.borrow().subscribers.keys().cloned().collect()
    }

    pub fn subscribe(&self, id: &str, handler: impl FnMut() + 'static) -> Subscription {
        let mut state = self.state.borrow_mut();
        let token = state.next_token;
        state.next_token += 1;
        state
            .subscribers
            .entry(id.to_string())
            .or_default()
            .insert(token, Rc::new(RefCell::new(handler)));
        Subscription {
            state: self.state.clone(),
            id: id.to_string(),
            token,
        }
    }

    /// Publishes a screen that has no compiled bytes (`document` nil clears it).
    pub fn publish_retained(&self, id: &str, retained: bool) {
        self.publish(id, None, retained);
    }

    /// Publishes compiled bytes; identical bytes of an earlier compiled publish change nothing.
    pub fn publish_compiled(&self, id: &str, compiled: Vec<u8>) -> bool {
        self.publish(id, Some(compiled), false)
    }

    fn publish(&self, id: &str, compiled: Option<Vec<u8>>, retained: bool) -> bool {
        {
            let mut state = self.state.borrow_mut();
            if let (Some(bytes), Some(current)) = (&compiled, state.snapshots.get(id))
                && !current.retained
                && current.compiled.as_ref() == Some(bytes)
            {
                return false;
            }
            state.revision = state.revision.wrapping_add(1);
            let revision = state.revision;
            state.snapshots.insert(
                id.to_string(),
                Snapshot {
                    compiled,
                    retained,
                    revision,
                },
            );
        }
        self.notify(id);
        true
    }

    /// Calls every subscriber of the id, in subscription order, with the table released, so a handler may
    /// subscribe or drop a subscription.
    pub fn notify(&self, id: &str) {
        let handlers: Vec<Handler> = self
            .state
            .borrow()
            .subscribers
            .get(id)
            .map(|handlers| handlers.values().cloned().collect())
            .unwrap_or_default();
        for handler in handlers {
            (handler.borrow_mut())();
        }
    }
}
