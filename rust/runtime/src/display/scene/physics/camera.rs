use super::super::camera_view::View;
use super::{InstanceId, Simulation, Simulations};
use loom_scene_2d::{CameraState, CameraView, Point};

#[derive(Default)]
pub(super) struct Tracking {
    config: Option<View>,
    pub(super) state: CameraState,
    pub(super) pending: f32,
    pub(super) reaim: bool,
    fallback: Option<Point>,
}

impl Simulation {
    pub(super) fn shake_camera(&mut self, amount: f32) {
        if self.camera.is_none() {
            return;
        }
        let track = self.tracking.get_or_insert_with(Default::default);
        if track.config.is_some() {
            track.state.shake(amount);
        } else {
            track.pending = (track.pending + amount.max(0.)).min(1.);
        }
    }

    fn camera_target(&self, view: &View, fallback: Option<Point>) -> (Option<Point>, [f32; 2]) {
        if !view.target.is_empty()
            && let Some(id) = self.body_named(&view.target)
        {
            let p = self.world.position(id) * self.config.scale;
            let v = self.world.linear_velocity(id) * self.config.scale;
            return (Some([p.x.into(), p.y.into()]), [v.x, v.y]);
        }
        (fallback, [0.; 2])
    }

    pub(super) fn step_camera(&mut self) {
        let Some(track) = self.tracking.as_ref() else {
            return;
        };
        let Some(config) = &track.config else { return };
        let (position, velocity) = self.camera_target(config, track.fallback);
        if let Some(track) = &mut self.tracking {
            track.reaim = false;
            track
                .state
                .step(self.clock.dt() as f32, self.size, position, velocity);
        }
    }
}

impl Simulations {
    pub(in crate::display::scene) fn camera_view(
        &mut self,
        id: InstanceId,
        view: &View,
        size: Point,
        fallback: Option<Point>,
        density: f64,
    ) -> Option<CameraView> {
        let sim = self.worlds.get_mut(&id)?;
        if sim.size != size || sim.reset_pending {
            return None;
        }
        let (position, _) = sim.camera_target(view, fallback);
        let track = sim.tracking.get_or_insert_with(Default::default);
        if track.config.as_ref() != Some(view) {
            view.configure(
                &mut track.state,
                size,
                sim.config.seed,
                sim.config.paused,
                position,
                if track.config.is_none() { sim.camera } else { None },
            );
            track.config = Some(view.clone());
            if track.pending > 0. {
                track.state.shake(std::mem::take(&mut track.pending));
            }
        }
        if track.fallback != fallback && !sim.config.paused {
            track.reaim = true;
        }
        track.fallback = fallback;
        track.state.show(sim.shown_alpha, size, position, density)
    }
}
