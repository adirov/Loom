use super::guard;
use loom_glass::{Point, Rect, rect_ops};
use loom_render::inline::media::{self, Placement, Visibility};

control_calls! {
    fn loom_inline_place(rect:Rect, dx:f64, dy:f64, bounds:Rect, first:bool, spoiler:bool, revealed:bool) -> Placement = Placement::default(),
        media::place(rect, Point { x: dx, y: dy }, (!first).then_some(bounds), spoiler, revealed);
    fn loom_inline_concealed(frame:Rect, spoiler:Rect) -> bool = false,
        media::concealed(frame, spoiler);
    fn loom_inline_visibility(bounds:Rect, visible:Rect) -> Visibility = Visibility::default(),
        media::visibility(bounds, visible);
    fn loom_inline_intersects(frame:Rect, visible:Rect) -> bool = false,
        rect_ops::intersects(frame, visible);
}
