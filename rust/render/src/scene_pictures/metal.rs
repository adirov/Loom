use super::{Session, World};
use loom_raster_3d::metal::Draw;
use std::sync::Arc;

pub fn select(session: &Session<'_>, enabled: bool) -> bool {
    select_passes(session, enabled, false)
}

pub fn select_passes(session: &Session<'_>, enabled: bool, ascii: bool) -> bool {
    let accepted = !enabled || super::DocumentScene::supports_native(session, ascii);
    session.set_native_3d(accepted && enabled);
    accepted
}

pub fn read<T>(
    session: &Session<'_>,
    identity: u64,
    work: impl FnOnce(&Draw) -> Option<T>,
) -> Option<T> {
    if !session.native_3d() {
        return None;
    }
    let scene = session.mounted_scene(identity)?;
    let world = (scene as Arc<dyn std::any::Any + Send + Sync>)
        .downcast::<World>()
        .ok()?;
    let live = world.0.try_lock().ok()?;
    work(live.draw.as_deref()?)
}
