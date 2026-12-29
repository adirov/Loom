use super::{DocumentScene, ModelLibrary, NoPhysics, Renderer, Rest, Snapshot, Trust};

pub fn model_pixels(
    page: &Snapshot<'_, '_>,
    size: [f32; 2],
    [width, height]: [usize; 2],
    data: &[u8],
) -> Option<Vec<u8>> {
    if !matches!(page.session.trust(), loom_runtime::model::Trust::App)
        || size.iter().any(|&n| !n.is_finite() || n < 1.)
        || [width, height]
            .iter()
            .any(|&n| n == 0 || n > loom_raster_3d::MAX_SIDE)
        || width.checked_mul(height)? > 67_108_864
        || data.len() > Trust::App.payload_limits().payload_bytes
    {
        return None;
    }
    let [root] = *DocumentScene::containers(page.session, 0, None, 2).as_slice() else {
        return None;
    };
    let mut asset = None;
    let mut multiple = false;
    DocumentScene::visit_files(page.session, |name, model| {
        if !model || asset.is_some() {
            multiple = true;
        } else if !name.is_empty() && name.len() <= 800 {
            asset = Some(name.to_owned());
        }
    });
    if multiple {
        return None;
    }
    let name = asset?;
    let resource = ModelLibrary::default()
        .asset("", None, Some(data), Trust::App)
        .ok();
    let mut scene = DocumentScene::new(Trust::App);
    scene.model_resource(&name, resource).ok()?;
    scene.driver.raster_size = Some([width, height]);
    let frame = scene
        .frame_session(
            page.session,
            page.session_id,
            root,
            0.,
            size,
            &mut NoPhysics,
            &mut Rest,
        )
        .ok()?;
    let mut renderer = Renderer::default();
    let image = renderer.draw(frame.picture, width, height).ok()?;
    Some(image.pixels.to_vec())
}
