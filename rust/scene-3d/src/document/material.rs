use super::*;
use loom_raster_3d::{MaterialPoint, MaterialShader};
use loom_shader_program::{Input, Kind, Machine};
use std::sync::{Arc, Mutex, MutexGuard};

const LANES: usize = 8;

pub(super) struct Executor {
    single: Machines<1>,
    wide: Machines<LANES>,
    cost: f64,
}

struct Machines<const N: usize> {
    first: Machine<N>,
    idle: Mutex<Vec<Machine<N>>>,
}
impl<const N: usize> Machines<N> {
    fn new(first: Machine<N>) -> Self {
        Self {
            first,
            idle: Mutex::default(),
        }
    }
    fn idle(&self) -> MutexGuard<'_, Vec<Machine<N>>> {
        self.idle.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn lend<T>(&self, work: impl FnOnce(&mut Machine<N>) -> T) -> T {
        let idle = self.idle().pop();
        let mut machine = idle.unwrap_or_else(|| self.first.clone());
        let result = work(&mut machine);
        self.idle().push(machine);
        result
    }
}

pub(crate) struct MaterialProgram {
    executor: Arc<Executor>,
    args: [V4; 8],
}
impl MaterialProgram {
    pub(super) fn read(r: Record<'_>, programs: &mut shaders::Programs) -> Option<Self> {
        let name = r.text("_0").or_else(|| r.text("name"))?;
        let executor = if let Some(executor) = programs.materials.get(name) {
            executor.clone()
        } else {
            let program = programs.lookup(r.values, name, Kind::Material)?;
            let machine = Machine::<1>::new(&program).ok()?;
            let executor = Arc::new(Executor {
                cost: machine.cost() + 30.,
                single: Machines::new(machine),
                wide: Machines::new(Machine::new(&program).ok()?),
            });
            programs.materials.insert(name.to_owned(), executor.clone());
            executor
        };
        Some(Self {
            executor,
            args: shaders::arguments(r),
        })
    }
    pub(crate) fn reads_time(&self) -> bool {
        self.executor.single.first.uses(Input::Time)
    }
    pub(crate) fn prepare(
        &self,
        model: Matrix,
        view: &loom_raster_3d::View,
        viewport: [usize; 2],
        size: [f32; 2],
        time: f64,
    ) -> Option<Arc<dyn MaterialShader>> {
        let eye = view.eye;
        let [x, y, z] = view.light.towards_sun;
        let local_eye = local_camera(model, eye);
        Some(Arc::new(BoundMaterial {
            executor: self.executor.clone(),
            light: [
                x,
                y,
                z,
                if view.light.projection.is_some() {
                    1.
                } else {
                    0.
                },
            ],
            time: (time % 3600.) as f32,
            viewport: viewport.map(|v| v as f32),
            args: self.args,
            model,
            scale: (viewport[0] as f32 / size[0].max(1.)).min(viewport[1] as f32 / size[1].max(1.)),
            eye,
            local_eye,
        }))
    }
}
fn local_camera(model: Matrix, eye: V) -> V {
    let [a, b, c, position] = model.map(xyz);
    let rows = [cross(b, c), cross(c, a), cross(a, b)];
    let determinant = dot(a, rows[0]);
    if determinant.abs() <= 1e-12 {
        return [0.; 3];
    }
    let offset = sub(eye, position);
    let scale = 1. / determinant;
    rows.map(|r| dot(r.map(|n| n * scale), offset))
}

struct BoundMaterial {
    executor: Arc<Executor>,
    light: V4,
    viewport: [f32; 2],
    time: f32,
    args: [V4; 8],
    model: Matrix,
    scale: f32,
    eye: V,
    local_eye: V,
}
impl std::fmt::Debug for BoundMaterial {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BoundMaterial")
            .field("cost", &self.executor.cost)
            .finish()
    }
}
impl BoundMaterial {
    fn set_up<const N: usize>(&self, machine: &mut Machine<N>) {
        let [x, y, z] = self.eye;
        machine.set(Input::Camera, &[x, y, z, 1.]);
        machine.set(Input::Light, &self.light);
        machine.set(Input::Viewport, &self.viewport);
        machine.set(Input::Time, &[self.time]);
        machine.set(Input::Scale, &[self.scale]);
        machine.set(
            Input::SurfaceModel,
            &std::array::from_fn::<_, 9, _>(|i| self.model[i / 3][i % 3]),
        );
        for (i, arg) in self.args.iter().enumerate() {
            machine.set_argument(i, *arg);
        }
    }
    fn run<const N: usize>(
        &self,
        machine: &mut Machine<N>,
        points: &[MaterialPoint],
    ) -> [[f32; N]; 4] {
        let points: [_; N] = std::array::from_fn(|i| points[i.min(points.len() - 1)]);
        machine.set_lanes(Input::SurfaceWorld, &lanes(&points, |p| p.world));
        machine.set_lanes(Input::SurfaceNormal, &lanes(&points, |p| unit(p.normal)));
        machine.set_lanes(Input::SurfaceColor, &lanes(&points, |p| p.color));
        machine.set_lanes(
            Input::SurfaceView,
            &lanes(&points, |p| unit(sub(self.eye, p.world))),
        );
        machine.set_lanes(Input::SurfaceScreen, &lanes(&points, |p| p.screen));
        machine.set_lanes(Input::SurfaceLocal, &lanes(&points, |p| p.local));
        machine.set_lanes(
            Input::SurfaceLocalNormal,
            &lanes(&points, |p| unit(p.local_normal)),
        );
        machine.set_lanes(
            Input::SurfaceLocalView,
            &lanes(&points, |p| unit(sub(self.local_eye, p.local))),
        );
        machine.run(u32::MAX)
    }
}
fn lanes<const N: usize, const M: usize>(
    points: &[MaterialPoint; N],
    value: impl Fn(&MaterialPoint) -> [f32; M],
) -> [[f32; N]; M] {
    let mut rows = [[0.; N]; M];
    for (i, p) in points.iter().enumerate() {
        for (row, value) in rows.iter_mut().zip(value(p)) {
            row[i] = value;
        }
    }
    rows
}
impl MaterialShader for BoundMaterial {
    fn cost(&self) -> f64 {
        self.executor.cost
    }
    fn shade(&self, p: MaterialPoint) -> V4 {
        self.executor.single.lend(|machine| {
            self.set_up(machine);
            self.run(machine, &[p]).map(|c| c[0])
        })
    }
    fn shade_all(&self, points: &[MaterialPoint], colors: &mut [V4]) {
        if let [p] = points {
            colors[0] = self.shade(*p);
            return;
        }
        self.executor.wide.lend(|machine| {
            self.set_up(machine);
            for (points, colors) in points.chunks(LANES).zip(colors.chunks_mut(LANES)) {
                let found = self.run(machine, points);
                for (i, color) in colors.iter_mut().enumerate() {
                    *color = found.map(|c| c[i]);
                }
            }
        });
    }
}

#[test]
fn local_camera_removes_translation_before_inverting_the_axes() {
    let model = [
        [0., 2., 0., 0.],
        [-3., 0., 0., 0.],
        [0., 0., 4., 0.],
        [5., 6., 7., 1.],
    ];
    assert_eq!(local_camera(model, [2., 10., 19.]), [2., 1., 3.]);
    let mut singular = model;
    singular[2] = singular[1];
    assert_eq!(local_camera(singular, [2., 10., 19.]), [0.; 3]);
}

#[cfg(test)]
fn bound(source: &str, name: &str) -> BoundMaterial {
    let program = loom_compiler::shader::compile(source, name).unwrap_or_else(|e| panic!("{e:?}"));
    let machine = Machine::<1>::new(&program).unwrap();
    BoundMaterial {
        executor: Arc::new(Executor {
            cost: machine.cost(),
            single: Machines::new(machine),
            wide: Machines::new(Machine::new(&program).unwrap()),
        }),
        light: [0.4, 0.8, 0.4, 1.],
        viewport: [640., 400.],
        time: 3.5,
        args: [[0.9, 0.5, 0.2, 1.]; 8],
        model: loom_raster_3d::IDENTITY,
        scale: 2.,
        eye: [0., 3., 9.],
        local_eye: [0., 3., 9.],
    }
}

#[test]
fn threads_shade_one_material_at_the_same_time() {
    let source = "LOOM_MATERIAL(flat) { return half4(half3(surface.color.rgb), 1); }";
    let material = bound(source, "flat");
    let machines = &material.executor.wide;
    let everyone = std::sync::Barrier::new(3);
    std::thread::scope(|scope| {
        for _ in 0..3 {
            scope.spawn(|| machines.lend(|_| everyone.wait()));
        }
    });
    assert_eq!(machines.idle().len(), 3);
    machines.lend(|_| assert_eq!(machines.idle().len(), 2));
    assert_eq!(machines.idle().len(), 3);
}

#[test]
fn many_points_get_the_colors_of_single_points() {
    let sources = [
        (
            "rim",
            "LOOM_MATERIAL(rim) {
                float edge = pow(1.0 - saturate(dot(normalize(surface.normal), surface.view)), 3.0);
                float3 tint = u.args[0].rgb * saturate(dot(surface.normal, u.light.xyz));
                return half4(half3(tint + edge), 1);
            }",
        ),
        (
            "tiles",
            "float bands(float x, int count) {
                for (int i = 1; i < count; i++) {
                    if (x < float(i) / float(count)) { return float(i - 1) / float(count - 1); }
                }
                return 1.0;
            }
            LOOM_MATERIAL(tiles) {
                float3 colors[3] = { float3(0.9, 0.4, 0.2), float3(0.2, 0.6, 0.9), surface.color.rgb };
                float3 color = colors[int(abs(floor(surface.world.x * 3))) % 3];
                if (fract(surface.local.z) < 0.2) { color = color * 0.4; }
                float sum = 0;
                for (int i = 0; i < 6; i++) {
                    if (sum > 1.5) { break; }
                    if (i == 2 && surface.screen.x > 0.5) { continue; }
                    sum += abs(sin(surface.world.y * float(i) + u.time));
                    colors[i % 3].x = sum;
                }
                if (surface.screen.y < 0.1) { return half4(1, 1, 1, 0); }
                return half4(half3(color * bands(sum * 0.4, 5) + colors[1].x * 0.1), 1);
            }",
        ),
        (
            "rays",
            "LOOM_MATERIAL(rays) {
                float3 p = surface.model * surface.localNormal + surface.localView;
                float2 q = floor(p.xy * 4) + ceil(p.yz) + round(p.zx * 2) + trunc(p.xy);
                float turn = atan2(p.y, p.x) + fmod(p.z, 0.3) + length(p) + exp(-p.x) + sqrt(p.y);
                return half4(half3(half2(fract(q * 0.37)), fract(turn)), surface.color.a);
            }",
        ),
    ];
    let mut seed = 1u64;
    let mut random = |low: f32, high: f32| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        low + (high - low) * (seed >> 48) as f32 / 65536.
    };
    for (name, source) in sources {
        let material = bound(source, name);
        for round in 0..400 {
            let points: Vec<_> = (0..1 + round % 70)
                .map(|i| {
                    let mut p = MaterialPoint {
                        world: std::array::from_fn(|_| random(-5., 5.)),
                        normal: std::array::from_fn(|_| random(-1., 1.)),
                        local: std::array::from_fn(|_| random(-1., 1.)),
                        local_normal: std::array::from_fn(|_| random(-1., 1.)),
                        color: std::array::from_fn(|_| random(0., 1.)),
                        screen: std::array::from_fn(|_| random(0., 1.)),
                    };
                    let odd = [f32::NAN, f32::INFINITY, -0., 1e30, -1e-30, 0.];
                    if round % 4 == 0 && i % 3 == 0 {
                        p.world[i % 2] = odd[i % 6];
                        p.normal[round % 3] = odd[(i + round) % 6];
                        p.local[(i + 1) % 3] = odd[round / 4 % 6];
                    }
                    p
                })
                .collect();
            let mut colors = vec![[0.; 4]; points.len()];
            material.shade_all(&points, &mut colors);
            for (p, found) in points.into_iter().zip(colors) {
                let expected = material.shade(p);
                let is_same =
                    |(a, b): (f32, f32)| a.to_bits() == b.to_bits() || a.is_nan() && b.is_nan();
                assert!(
                    found.into_iter().zip(expected).all(is_same),
                    "{name}: {found:?} is not {expected:?} at {p:?}"
                );
            }
        }
    }
}
