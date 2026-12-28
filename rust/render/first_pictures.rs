use super::{super::{loom_image_session, still}, HostPicture};
use loom_bridge::InstanceId;
use loom_render::page_paint::{First, ImageRequest};
use std::collections::HashMap;

struct Held {
    name: String,
    shade: (Option<u32>, bool),
    picture: HostPicture,
    image: still::DerivedImage,
    frame: u64,
}

#[derive(Default)]
struct View {
    entered: String,
    held: Vec<Held>,
    frame: u64,
}

/// The pictures that views with `holdsFirst` keep while the app delivers others for the same name.
#[derive(Default)]
pub(super) struct FirstPictures {
    session: u64,
    views: HashMap<InstanceId, View>,
}

impl View {
    fn drop_where(&mut self, is_dropped: impl Fn(&Held) -> bool) {
        self.held.retain(|held| {
            let goes = is_dropped(held);
            if goes {
                still::loom_image_close_derived(held.image);
            }
            !goes
        });
    }
}

impl FirstPictures {
    pub(super) fn picture(&mut self, request: &ImageRequest<'_>, first: First, next: Option<HostPicture>, frame: u64) -> Option<HostPicture> {
        let session = loom_image_session();
        if self.session != session {
            self.views.clear();
            self.session = session;
        }
        if next.is_none() && !self.views.contains_key(&request.identity) {
            return None;
        }
        let (name, shade) = (request.name.as_ref(), (request.tint_rgba, request.grayscale));
        let view = self.views.entry(request.identity).or_default();
        view.frame = frame;
        let enters = first == First::Shown;
        if enters && view.entered != name {
            view.entered = name.to_owned();
            view.drop_where(|held| held.name == name);
        }
        if let Some(held) = view.held.iter_mut().find(|held| held.name == name)
            && (!enters || held.shade == shade || next.is_none())
        {
            held.frame = frame;
            return Some(held.picture);
        }
        let next = next.filter(|_| enters)?;
        let image = still::copied(next.id)?;
        view.drop_where(|held| held.name == name || held.frame != frame);
        let picture = HostPicture { id: image.id, width: next.width, height: next.height, is_hosted: true, ..Default::default() };
        view.held.push(Held { name: name.to_owned(), shade, picture, image, frame });
        Some(picture)
    }

    /// The view no longer has the modifier.
    pub(super) fn forget(&mut self, identity: InstanceId) {
        if let Some(mut view) = self.views.remove(&identity) {
            view.drop_where(|_| true);
        }
    }

    /// Forgets the views that are gone. A row that only scrolled away keeps its picture.
    pub(super) fn keep(&mut self, frame: u64, stays: impl Fn(InstanceId) -> bool) {
        self.views.retain(|identity, view| {
            let is_kept = view.frame == frame || stays(*identity);
            if !is_kept {
                view.drop_where(|_| true);
            }
            is_kept
        });
    }
}

impl Drop for FirstPictures {
    fn drop(&mut self) {
        if self.session == loom_image_session() {
            self.keep(u64::MAX, |_| false);
        }
    }
}
