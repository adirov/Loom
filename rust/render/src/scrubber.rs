use crate::{
    list::BoxShape,
    page_paint::{ImageRequest, foreground},
    placement::Placement,
    runtime::{DisplayLayer, packed},
};
use loom_runtime::{display::Ink, model::Value, page::Snapshot};

pub(super) fn request(
    snapshot: &Snapshot<'_, '_>,
    layer: &DisplayLayer,
) -> Option<ImageRequest<'static>> {
    let name = snapshot.display.drawing()?.scrubber_name(layer.element)?;
    let ink = snapshot.layout.paint(layer.element).foreground;
    named(snapshot, layer, name, ink)
}

pub(super) fn icon(
    snapshot: &Snapshot<'_, '_>,
    layer: &DisplayLayer,
    name: &str,
) -> Option<ImageRequest<'static>> {
    let layout = snapshot.layout;
    let mut request = named(snapshot, layer, name, foreground(layout, layer.element))?;
    let tint = layout.paint(layer.element).tint.shown();
    request.tint_rgba = tint.map(|ink| packed(layout.theme.rgba(ink), 1.));
    Some(request)
}

fn named(
    snapshot: &Snapshot<'_, '_>,
    layer: &DisplayLayer,
    name: &str,
    ink: Ink,
) -> Option<ImageRequest<'static>> {
    let color = |token| packed(snapshot.layout.theme.color(ink, token), 1.);
    Some(ImageRequest {
        identity: snapshot
            .session
            .instances()
            .get(layer.instance as usize)?
            .identity,
        name: name.to_owned().into(),
        shape: BoxShape {
            frame: layer.frame,
            ..Default::default()
        },
        placement: Placement::Stretch,
        sampling: Default::default(),
        mode: "stretch".into(),
        tint_rgba: None,
        accent_rgba: color("accent"),
        current_rgba: color("text"),
        tint: Value::Null,
        symbol: Value::Null,
        grayscale: false,
        inline_emoji: false,
        original_colors: false,
        asked: None,
        optional: false,
        bitmap: false,
        placeholder_gradient: None,
        first: None,
    })
}
