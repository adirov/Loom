use super::{DocumentScene, NoPhysics, Rest, SceneClock};
use loom_runtime::{
    host::{LibraryCall, LibraryHost, SceneHost},
    model::Value,
    session::Input,
    values::{Error, Result},
};
use loom_scene_3d::GameAnswer;
use std::sync::Mutex;

pub(super) struct World(pub Mutex<Live>);

pub(super) struct Live {
    pub document: Box<DocumentScene>,
    pub draw: Option<Box<loom_raster_3d::metal::Draw>>,
    pub clock: SceneClock,
    pub size: [f32; 2],
    pub moved: bool,
    pub lively: bool,
    pub raster_motion: bool,
    pub more: bool,
    pub host_ticks: bool,
    pub pending: Option<f64>,
    pub fixed: Option<Fixed>,
    pub origin: [f64; 2],
    pub press: Option<[f64; 2]>,
    pub hover: String,
}

#[derive(Default)]
pub(super) struct Fixed {
    elapsed: Option<f64>,
    steps: std::collections::VecDeque<Option<(f64, f64)>>,
    began: Option<std::time::Instant>,
}

impl SceneHost for World {
    fn time(&self) -> f64 {
        self.0.lock().map_or(0., |w| (w.document.driver.time * 10000.).round() / 10000.)
    }

    fn listener(&self) -> Option<([[f32; 3]; 3], bool)> {
        self.0.lock().ok()?.document.driver.listener()
    }

    fn sound_position(&self, identity: u64) -> Option<[f32; 3]> {
        self.0.lock().ok()?.document.driver.sound_position(identity)
    }

    fn take_events(&self) -> Vec<loom_runtime::host::SceneEvent> {
        self.0.lock().map(|mut world| world.document.take_events()).unwrap_or_default()
    }

    fn take_host_tick(&self) -> Option<f64> {
        let mut world = self.0.lock().ok()?;
        world.host_ticks = true;
        world.pending.take()
    }

    fn pointer(&self, point: [f64; 2], phase: u32) -> Option<(String, [f64; 3])> {
        let mut world = self.0.lock().ok()?;
        if phase == 3 && world.document.hover_paused { return None; }
        let local = [point[0] - world.origin[0], point[1] - world.origin[1]];
        let inside = (0..2).all(|i| (0.0..f64::from(world.size[i])).contains(&local[i]));
        let grab_only = phase == 9;
        let phase = if grab_only { 0 } else { phase };
        if (phase != 0 || inside) && phase != 3 && world.document.grab(local, phase) {
            world.press = None;
            world.moved = true;
            return (phase < 2).then_some((String::new(), [0.; 3]));
        }
        match phase {
            0 => {
                if grab_only { return None; }
                world.press = inside.then_some(local);
                inside.then_some((String::new(), [0.; 3]))
            }
            1 | 2 => {
                let start = world.press.take()?;
                if (local[0] - start[0]).hypot(local[1] - start[1]) > 4. { return None; }
                if phase == 1 { world.press = Some(start); return None; }
                world.document.pointer_hit(start, false)
            }
            3 if world.press.is_none() => {
                let hit = inside.then(|| world.document.pointer_hit(local, true)).flatten().unwrap_or_default();
                if world.hover == hit.0 { return None; }
                world.hover.clone_from(&hit.0);
                Some(hit)
            }
            8 => { world.press = None; None }
            _ => None,
        }
    }

    fn host_fixed(&self, now: f64) -> Option<f64> {
        let mut world = self.0.lock().ok()?;
        let Live { fixed, document, clock, moved, .. } = &mut *world;
        let state = fixed.get_or_insert_with(Fixed::default);
        if now == 0. || document.driver.paused { return None; }
        let driver = &mut document.driver;
        if let Some(began) = state.began.take() {
            driver.scene.set_tick_time(None);
            driver.budget.record(began.elapsed().as_secs_f64() * 1000.);
            driver.scene.step_physics();
        } else if state.elapsed.is_none() {
            let dt = clock.tick(now);
            if dt <= 0. { return None; }
            *moved = true;
            state.elapsed = Some(dt);
            state.steps.extend(driver.scene.fixed_steps(dt.min(0.1)));
        }
        while let Some(step) = state.steps.pop_front() {
            if let Some((time, interval)) = step && !driver.budget.frozen {
                driver.scene.set_tick_time(Some(time));
                state.began = Some(std::time::Instant::now());
                return Some(interval);
            }
            driver.scene.step_physics();
        }
        None
    }

    fn wants_frame(&self, ticks: bool, fixed: bool) -> bool {
        self.0.lock().is_ok_and(|world| {
            let driver = &world.document.driver;
            world.more || world.moved || !driver.paused &&
                (world.lively || fixed || world.fixed.is_some() || (ticks || world.host_ticks) && driver.ticking)
        })
    }

    fn action(&self, name: &str, args: &[Value], values: loom_runtime::values::Values<'_>) {
        if let Ok(mut world) = self.0.lock()
            && world.document.world_action(values, name, args)
        {
            world.moved = true;
            world.lively = true;
        }
    }

    fn advance(
        &self,
        now: f64,
        fixed_tick: Option<&mut dyn FnMut(f64) -> Result<()>>,
    ) -> Result<Option<f64>> {
        let mut world = self.0.lock().map_err(|_| Error::PageFault)?;
        let dt = world.fixed.as_mut().and_then(|s| s.elapsed.take()).unwrap_or_else(|| world.clock.tick(now));
        if dt <= 0. || world.document.driver.paused {
            return Ok(None);
        }
        if let Some(tick) = fixed_tick {
            let steps = world.document.driver.scene.fixed_steps(dt.min(0.1));
            for step in steps {
                if let Some((time, interval)) = step
                    && !world.document.driver.budget.frozen
                {
                    world.document.driver.scene.set_tick_time(Some(time));
                    drop(world);
                    let start = std::time::Instant::now();
                    let result = tick(interval);
                    let elapsed = start.elapsed();
                    world = self.0.lock().map_err(|_| Error::PageFault)?;
                    world.document.driver.scene.set_tick_time(None);
                    result?;
                    world
                        .document
                        .driver
                        .budget
                        .record(elapsed.as_secs_f64() * 1000.);
                }
                world.document.driver.scene.step_physics();
            }
        }
        let size = world.size;
        let frame = world
            .document
            .driver
            .frame(dt, size, &[], &mut NoPhysics, &mut Rest);
        let (tick, lively) = (frame.tick, frame.lively);
        world.moved |= world.lively || lively;
        world.lively = lively || world.raster_motion;
        if world.host_ticks && let Some(dt) = tick {
            world.pending = Some((world.pending.unwrap_or(0.) + dt).min(0.25));
        }
        Ok(tick)
    }
}

impl LibraryHost for World {
    fn resolve(&self, name: &str, args: &[Value], call: &mut LibraryCall<'_, '_>) -> Result<()> {
        if !matches!(
            name,
            "g3d.time"
                | "g3d.position"
                | "g3d.body"
                | "g3d.vehicle"
                | "g3d.raycast"
                | "g3d.shapeCast"
                | "g3d.fixedTime"
                | "g3d.contacts"
                | "g3d.velocity"
                | "g3d.hit"
                | "g3d.pick"
                | "g3d.joints"
                | "g3d.clips"
                | "g3d.navNearest"
                | "g3d.navPath"
        ) {
            return Ok(());
        }
        let mut world = self.0.lock().map_err(|_| Error::PageFault)?;
        match world.document.world_query(call.values(), name, args) {
            Some(GameAnswer::Vehicle {
                speed,
                wheels,
                contacts,
                steer,
            }) => call.answer(Input::Record(&[
                ("speed", Input::Double(speed)),
                ("wheels", Input::Int(wheels as i64)),
                ("contacts", Input::Int(contacts as i64)),
                ("steer", Input::Double(steer)),
            ])),
            Some(GameAnswer::Body(b)) => {
                let number = |n| Input::Double(f64::from(n));
                call.answer(Input::Record(&[
                    ("position", Input::List(&b.position.map(number))),
                    ("center", Input::List(&b.center.map(number))),
                    ("rotation", Input::List(&b.rotation.map(number))),
                    ("velocity", Input::List(&b.velocity.map(number))),
                    ("spin", Input::List(&b.spin.map(number))),
                    ("forward", Input::List(&b.forward.map(number))),
                    ("up", Input::List(&b.up.map(number))),
                    ("right", Input::List(&b.right.map(number))),
                    ("mass", number(b.mass)),
                    ("awake", Input::Bool(b.awake)),
                ]))
            }
            Some(GameAnswer::Path(path)) => {
                let points: Vec<_> = path.into_iter().map(|p| p.map(Input::Double)).collect();
                let items: Vec<_> = points.iter().map(|p| Input::List(p)).collect();
                call.answer(Input::List(&items))
            }
            Some(GameAnswer::Point(point)) => call.answer(Input::List(&point.map(Input::Double))),
            Some(GameAnswer::Time(time)) => call.answer(Input::Double(time)),
            Some(GameAnswer::Node(node)) => call.answer(Input::Text(&node)),
            Some(GameAnswer::Names(names)) => call.answer(Input::List(
                &names.iter().map(|v| Input::Text(v)).collect::<Vec<_>>(),
            )),
            Some(GameAnswer::Contacts(contacts)) => {
                let n = |v: f32| Input::Double(f64::from(v));
                let vectors: Vec<_> = contacts
                    .iter()
                    .map(|(_, normal, point, _)| (normal.map(n), point.map(n)))
                    .collect();
                let rows: Vec<_> = contacts
                    .iter()
                    .zip(&vectors)
                    .map(|((id, _, _, impulse), (normal, point))| {
                        [
                            ("id", Input::Text(id)),
                            ("normal", Input::List(normal)),
                            ("point", Input::List(point)),
                            ("impulse", n(*impulse)),
                        ]
                    })
                    .collect();
                let records: Vec<_> = rows.iter().map(|r| Input::Record(r)).collect();
                call.answer(Input::List(&records))
            }
            Some(GameAnswer::Ray {
                id,
                point: [x, y, z],
                normal: [nx, ny, nz],
                fraction,
            }) => {
                let entries = [
                    ("id", Input::Text(&id)),
                    ("x", Input::Double(x)),
                    ("y", Input::Double(y)),
                    ("z", Input::Double(z)),
                    ("nx", Input::Double(nx)),
                    ("ny", Input::Double(ny)),
                    ("nz", Input::Double(nz)),
                    ("fraction", Input::Double(fraction.unwrap_or_default())),
                ];
                call.answer(Input::Record(
                    &entries[..7 + usize::from(fraction.is_some())],
                ))
            }
            Some(GameAnswer::Pick {
                id,
                point: [x, y, z],
            }) => call.answer(Input::Record(&[
                ("id", Input::Text(&id)),
                ("x", Input::Double(x)),
                ("y", Input::Double(y)),
                ("z", Input::Double(z)),
            ])),
            _ => call.answer(Input::Null),
        }
    }
}
