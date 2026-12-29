use super::{Affine, Frame, Grid, PageLayout};
use crate::display::effects::Fields;
use crate::layout::page::label;
use crate::model::Value;
use crate::values::{Result, Values};
use loom_scene_2d::{CameraOptions, CameraState, Point, world_size};

#[derive(Clone, Debug, PartialEq)]
pub(in crate::display) struct View {
    world: Option<Point>,
    pub(super) target: String,
    options: CameraOptions<'static>,
}

#[allow(clippy::too_many_arguments)]
pub fn host_camera(
    values: Values<'_>,
    record: Value,
    camera: &mut CameraState,
    world: Option<Point>,
    size: Point,
    seed: u64,
    paused: bool,
    position: Option<Point>,
) -> Result<bool> {
    let Some(view) = View::read(&Fields { values, record })? else {
        return Ok(false);
    };
    camera.configure(
        Some(CameraOptions {
            target: &view.target,
            ..view.options
        }),
        world,
        size,
        seed,
        paused,
        position,
    );
    Ok(true)
}

impl View {
    pub(in crate::display) fn read(fields: &Fields<'_>) -> Result<Option<Self>> {
        let Some(record) = fields.find("camera")? else {
            return Ok(None);
        };
        if record == Value::Null {
            return Ok(None);
        }
        let camera = Fields {
            values: fields.values,
            record,
        };
        let fixed = camera
            .input("case")?
            .text()
            .or(fields.input("camera")?.text())
            == Some("fixed");
        let target = camera.input("_0")?.text().unwrap_or_default().to_owned();
        let bounds = match camera.list("bounds")? {
            Some([x, y, w, h]) => {
                Some([x, y, w, h].map(|&v| fields.values.double(v).unwrap_or_default()))
            }
            _ => None,
        };
        Ok(Some(Self {
            world: fields.point("world")?.and_then(world_size),
            target,
            options: CameraOptions {
                fixed,
                at: camera.point("at")?.or(camera.point("_0")?),
                bounds,
                zoom: camera.length("zoom")?,
                smoothing: camera.length("smoothing")?,
                dead_zone: camera.point("deadZone")?,
                look_ahead: camera.point("lookAhead")?,
                look_ahead_x: camera.length("lookAhead")?,
                look_ahead_smoothing: camera.length("lookAheadSmoothing")?,
                shake: camera.length("shake")?,
                decay: camera.length("shakeDecay")?,
                ..Default::default()
            },
        }))
    }

    fn target_point(page: &PageLayout, root: u32, name: u32, level: usize) -> Option<Point> {
        if level >= crate::display::list::MAX_DEPTH {
            return None;
        }
        let tree = &page.layout.tree;
        for &e in tree.children(root) {
            let node = tree.n(e);
            let frame = node.frame;
            if node.name == name {
                let [x, y] = page.turn(e).offset;
                return Some([
                    frame.x + frame.width * 0.5 + x,
                    frame.y + frame.height * 0.5 + y,
                ]);
            }
            if let Some([x, y]) = Self::target_point(page, e, name, level + 1) {
                return Some([frame.x + x, frame.y + y]);
            }
        }
        None
    }

    pub(super) fn configure(
        &self,
        camera: &mut CameraState,
        size: Point,
        seed: u64,
        paused: bool,
        position: Option<Point>,
        previous: Option<[f64; 3]>,
    ) {
        let options = CameraOptions {
            target: &self.target,
            ..self.options.clone()
        };
        if !paused && options.fixed && let Some([x, y, zoom]) = previous && zoom > 0. {
            let at = [(size[0] * 0.5 - x) / zoom, (size[1] * 0.5 - y) / zoom];
            let initial = CameraOptions { at: Some(at), ..options.clone() };
            camera.configure(Some(initial), self.world, size, seed, true, position);
        }
        camera.configure(Some(options), self.world, size, seed, paused, position);
    }

    pub(super) fn transform(
        &self,
        page: &PageLayout,
        root: u32,
        frame: Frame,
        grid: Grid,
    ) -> Option<Affine> {
        let size = [frame.width, frame.height];
        let position = label(&self.target).and_then(|name| Self::target_point(page, root, name, 0));
        let id = page.identity(root);
        let tracked = page
            .game_queries
            .as_ref()
            .and_then(|link| link.lock().ok()?.simulations.upgrade())
            .and_then(|sims| {
                sims.lock()
                    .ok()?
                    .camera_view(id, self, size, position, grid.density())
            });
        let view = match tracked {
            Some(view) => view,
            None => {
                let mut camera = CameraState::default();
                self.configure(&mut camera, size, 0, true, position, None);
                camera.show(1., size, position, grid.density())?
            }
        };
        let [x, y] = view.content_origin();
        let zoom = f64::from(view.zoom);
        Some(
            Affine::moved(-frame.x - x, -frame.y - y)
                .then(Affine::scaled(zoom, zoom))
                .then(Affine::moved(frame.x, frame.y)),
        )
    }
}
