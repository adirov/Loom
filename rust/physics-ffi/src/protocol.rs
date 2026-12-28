use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use loom_physics::Kernels;
use loom_physics::collide::{ClipVertex, Collide, LocalManifold, Scratch, TerrainManifold};
use loom_physics::deformables::{
    ParticleBody, ParticleBodySpec, ParticleCollider, ParticleKind, ParticleObstacles,
    ParticleReach, ParticleSensor, ParticleSensorTracker, ParticleSurface, ParticleSurfaces,
    SoftStep,
};
use loom_physics::distance::p3_distance_default;
use loom_physics::heightfield::{HeightSamples, HeightfieldPatch};
use loom_physics::hull_lanes::{HullLanes, TriangleLanes};
use loom_physics::hull_wrap::HullWrap;
use loom_physics::islands::BodyFlags;
use loom_physics::limits::Limits;
use loom_physics::math::{Aabb, F4, M3, Quat, Transform, V3, rotate, world_inertia};
use loom_physics::scenes::Scenes;
use loom_physics::shapes::{
    Edge, Face, Geometry, GeometryRows, HullBuild, HullBuilder, MAX_POLY_VERTICES, Mass, MassData,
    PolyData, Proxy, ShapeKind,
};
use loom_physics::tree::{BoxTree, TreePath};
use loom_physics::world::World;
use loom_physics::world_types::{
    BodyDef, BodyType, ContactEvent, ContactFlags, JointDef, JointType, QueryShape, SatCache,
    ShapeDef, ShapeFlags, WorldDef,
};

use crate::{
    LOOM_PHYSICS_ERR_INVALID_HANDLE, LOOM_PHYSICS_ERR_PANIC, LOOM_PHYSICS_ERR_PROTOCOL,
    LOOM_PHYSICS_OK,
};

pub const SNAP_BODIES: u32 = 1 << 0;
pub const SNAP_SHAPES: u32 = 1 << 1;
pub const SNAP_JOINTS: u32 = 1 << 2;
pub const SNAP_EVENTS: u32 = 1 << 3;
pub const SNAP_TOUCHING: u32 = 1 << 4;
pub const SNAP_MEMORY: u32 = 1 << 5;
pub const SNAP_ALL: u32 = SNAP_BODIES | SNAP_SHAPES | SNAP_JOINTS | SNAP_EVENTS | SNAP_TOUCHING;

pub const WORLD_OP_SET_DEF: u8 = 0x01;
pub const WORLD_OP_SET_WATCHDOG: u8 = 0x02;
pub const WORLD_OP_SET_PROFILING: u8 = 0x03;

pub const WORLD_OP_CREATE_BODY: u8 = 0x10;
pub const WORLD_OP_DESTROY_BODY: u8 = 0x11;
pub const WORLD_OP_SET_MASS: u8 = 0x12;
pub const WORLD_OP_SET_TRANSFORM: u8 = 0x13;
pub const WORLD_OP_SET_LINEAR_VELOCITY: u8 = 0x14;
pub const WORLD_OP_SET_ANGULAR_VELOCITY: u8 = 0x15;
pub const WORLD_OP_APPLY_LINEAR_IMPULSE: u8 = 0x16;
pub const WORLD_OP_APPLY_ANGULAR_IMPULSE: u8 = 0x17;
pub const WORLD_OP_APPLY_FORCE: u8 = 0x18;
pub const WORLD_OP_APPLY_TORQUE: u8 = 0x19;
pub const WORLD_OP_WAKE: u8 = 0x1A;
pub const WORLD_OP_SLEEP: u8 = 0x1B;

pub const WORLD_OP_ADD_SHAPE: u8 = 0x20;
pub const WORLD_OP_ADD_SHAPES: u8 = 0x21;
pub const WORLD_OP_ADD_HEIGHTFIELD_PREPARED: u8 = 0x22;
pub const WORLD_OP_REFIT_HEIGHTFIELD: u8 = 0x23;

pub const WORLD_OP_CREATE_JOINT: u8 = 0x30;
pub const WORLD_OP_DESTROY_JOINT: u8 = 0x31;
pub const WORLD_OP_SET_MOTOR_SPEED: u8 = 0x32;

pub const WORLD_OP_STEP: u8 = 0x40;
pub const WORLD_OP_GET_SNAPSHOT: u8 = 0x41;
pub const WORLD_OP_SLEEP_ISLANDS: u8 = 0x42;

pub const WORLD_OP_RAY_CAST_CLOSEST: u8 = 0x50;
pub const WORLD_OP_OVERLAP: u8 = 0x51;
pub const WORLD_OP_SHAPE_CAST: u8 = 0x52;
pub const WORLD_OP_PARTICLE_COLLIDERS: u8 = 0x53;
pub const WORLD_OP_HINGE_ANGLE: u8 = 0x54;
pub const WORLD_OP_SLIDER_TRANSLATION: u8 = 0x55;
pub const WORLD_OP_MEMORY_REPORT: u8 = 0x56;
pub const WORLD_OP_CONTACT_IMPULSE: u8 = 0x57;
pub const WORLD_OP_INVERSE_ANGULAR_MASS: u8 = 0x58;
pub const WORLD_OP_SHAPE_AABB: u8 = 0x59;

pub const WORLD_OP_SCENE_GROUND: u8 = 0x60;
pub const WORLD_OP_SCENE_TOWER: u8 = 0x61;
pub const WORLD_OP_SCENE_PYRAMID: u8 = 0x62;
pub const WORLD_OP_SCENE_SQUARE_PYRAMID: u8 = 0x63;
pub const WORLD_OP_SCENE_HEIGHTFIELD_GROUND: u8 = 0x64;
pub const WORLD_OP_SCENE_WALLS: u8 = 0x65;
pub const WORLD_OP_SCENE_MIXED: u8 = 0x66;

pub const WORLD_OP_INSPECT_WORLD: u8 = 0x70;
pub const WORLD_OP_ADD_POLY: u8 = 0x71;
pub const WORLD_OP_ADD_TRIANGLE: u8 = 0x72;
pub const WORLD_OP_SHAPE_MASS: u8 = 0x73;
pub const WORLD_OP_LISTED_CONTACTS: u8 = 0x74;
pub const WORLD_OP_CONTACT_ENDS_CONTACTS: u8 = 0x75;
pub const WORLD_OP_MUTATE_TEST_STATE: u8 = 0x76;
pub const WORLD_OP_COLLIDE_POLYS: u8 = 0x77;
pub const WORLD_OP_SEGMENT_POLY: u8 = 0x78;
pub const WORLD_OP_TRIANGLE_EDGES: u8 = 0x79;
pub const WORLD_OP_TRANSFORM_TRIANGLE_AND_COLLIDE: u8 = 0x7A;

pub const DEFORM_OP_STEP: u8 = 0x01;
pub const DEFORM_OP_SET_PARAMS: u8 = 0x02;
pub const DEFORM_OP_ROTATE: u8 = 0x03;
pub const DEFORM_OP_WAKE: u8 = 0x04;
pub const DEFORM_OP_MOVE_BY: u8 = 0x05;
pub const DEFORM_OP_KICK: u8 = 0x06;
pub const DEFORM_OP_BEGIN_GRAB: u8 = 0x07;
pub const DEFORM_OP_UPDATE_GRAB: u8 = 0x08;
pub const DEFORM_OP_RAYCAST: u8 = 0x09;
pub const DEFORM_OP_GET_SNAPSHOT: u8 = 0x0A;
pub const DEFORM_OP_CLONE: u8 = 0x0B;
pub const DEFORM_OP_STEP_BEGIN: u8 = 0x0C;
pub const DEFORM_OP_STEP_ITER: u8 = 0x0D;
pub const DEFORM_OP_STEP_FINISH: u8 = 0x0E;
pub const DEFORM_OP_GET_VELOCITIES: u8 = 0x0F;

pub const STATELESS_OP_COLLIDER_PROJECT: u8 = 0x01;
pub const STATELESS_OP_OBSTACLES_PROJECT: u8 = 0x02;
pub const STATELESS_OP_SURFACE_CREATE: u8 = 0x03;
pub const STATELESS_OP_SURFACE_PROJECT: u8 = 0x04;
pub const STATELESS_OP_SURFACES_PROJECT: u8 = 0x05;
pub const STATELESS_OP_REACH_IS_PASSED: u8 = 0x06;
pub const STATELESS_OP_HEIGHT_SAMPLES_PATCH_RANGES: u8 = 0x07;
pub const STATELESS_OP_HULL_BUILD: u8 = 0x08;
pub const STATELESS_OP_DISTANCE_QUERY: u8 = 0x09;
pub const STATELESS_OP_SOFT_STEP_GAS_COMPLIANCE: u8 = 0x0A;
pub const STATELESS_OP_HULL_BOX: u8 = 0x0B;
pub const STATELESS_OP_HULL_MASS: u8 = 0x0C;
pub const STATELESS_OP_HULL_WRAP_CHECK: u8 = 0x0D;
pub const STATELESS_OP_HULL_LANES_OP: u8 = 0x0E;
pub const STATELESS_OP_TERRAIN_MANIFOLD_BATCH: u8 = 0x0F;
pub const STATELESS_OP_HEIGHTFIELD_PATCH_OP: u8 = 0x10;
pub const STATELESS_OP_MASS_OP: u8 = 0x11;
pub const STATELESS_OP_TREE_PATH_BATCH: u8 = 0x12;
pub const STATELESS_OP_PROXY_DISTANCE: u8 = 0x13;

const MAX_DEFORM_SUBSTEPS: u32 = 100_000;
const MAX_WORLD_SUBSTEPS: u32 = 1024;

struct Slot<T> {
    generation: u32,
    item: Option<Arc<Mutex<T>>>,
}

struct HandleTable<T> {
    slots: Vec<Slot<T>>,
    free: Vec<usize>,
}

impl<T> HandleTable<T> {
    const fn new() -> Self {
        Self {
            slots: Vec::new(),
            free: Vec::new(),
        }
    }

    fn insert(&mut self, value: T) -> u64 {
        let arc = Arc::new(Mutex::new(value));
        if let Some(index) = self.free.pop() {
            let slot = &mut self.slots[index];
            slot.item = Some(arc);
            encode_handle(slot.generation, index)
        } else {
            let index = self.slots.len();
            self.slots.push(Slot {
                generation: 1,
                item: Some(arc),
            });
            encode_handle(1, index)
        }
    }

    fn get(&self, handle: u64) -> Option<Arc<Mutex<T>>> {
        let (generation, index) = decode_handle(handle)?;
        let slot = self.slots.get(index)?;
        if slot.generation != generation {
            return None;
        }
        slot.item.as_ref().map(Arc::clone)
    }

    fn remove(&mut self, handle: u64) -> bool {
        let Some((generation, index)) = decode_handle(handle) else {
            return false;
        };
        let Some(slot) = self.slots.get_mut(index) else {
            return false;
        };
        if slot.generation != generation || slot.item.is_none() {
            return false;
        }
        slot.item = None;
        slot.generation = slot.generation.wrapping_add(1).max(1);
        self.free.push(index);
        true
    }
}

fn encode_handle(generation: u32, index: usize) -> u64 {
    ((generation as u64) << 32) | ((index as u64) + 1)
}

fn decode_handle(handle: u64) -> Option<(u32, usize)> {
    if handle == 0 {
        return None;
    }
    let low = (handle & 0xFFFF_FFFF) as usize;
    let generation = (handle >> 32) as u32;
    if low == 0 || generation == 0 {
        return None;
    }
    Some((generation, low - 1))
}

struct WorldSession {
    world: Box<World>,
    last_out: Vec<u8>,
    step_records: Option<Range<usize>>,
}

struct DeformableSession {
    body: ParticleBody,
    pinned: Vec<bool>,
    tracker: ParticleSensorTracker,
    sensor_keys: HashMap<String, i32>,
    last_out: Vec<u8>,
}

fn worlds() -> &'static Mutex<HandleTable<WorldSession>> {
    static TABLE: OnceLock<Mutex<HandleTable<WorldSession>>> = OnceLock::new();
    TABLE.get_or_init(|| Mutex::new(HandleTable::new()))
}

fn deformables() -> &'static Mutex<HandleTable<DeformableSession>> {
    static TABLE: OnceLock<Mutex<HandleTable<DeformableSession>>> = OnceLock::new();
    TABLE.get_or_init(|| Mutex::new(HandleTable::new()))
}

fn trees() -> &'static Mutex<HandleTable<BoxTree>> {
    static TABLE: OnceLock<Mutex<HandleTable<BoxTree>>> = OnceLock::new();
    TABLE.get_or_init(|| Mutex::new(HandleTable::new()))
}

struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    const fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.buf.len().saturating_sub(self.pos)
    }

    fn finish(&self) -> Result<(), i32> {
        if self.pos == self.buf.len() {
            Ok(())
        } else {
            Err(LOOM_PHYSICS_ERR_PROTOCOL)
        }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], i32> {
        let end = self.pos.checked_add(n).ok_or(LOOM_PHYSICS_ERR_PROTOCOL)?;
        if end > self.buf.len() {
            return Err(LOOM_PHYSICS_ERR_PROTOCOL);
        }
        let slice = &self.buf[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8, i32> {
        Ok(self.take(1)?[0])
    }

    fn bool(&mut self) -> Result<bool, i32> {
        Ok(self.u8()? != 0)
    }

    fn u32(&mut self) -> Result<u32, i32> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn i32(&mut self) -> Result<i32, i32> {
        let b = self.take(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn u64(&mut self) -> Result<u64, i32> {
        let b = self.take(8)?;
        Ok(u64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    fn f32(&mut self) -> Result<f32, i32> {
        let b = self.take(4)?;
        Ok(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn f64(&mut self) -> Result<f64, i32> {
        let b = self.take(8)?;
        Ok(f64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    fn v3(&mut self) -> Result<V3, i32> {
        Ok(V3::new(self.f32()?, self.f32()?, self.f32()?))
    }

    fn f4(&mut self) -> Result<F4, i32> {
        Ok(F4::new(self.f32()?, self.f32()?, self.f32()?, self.f32()?))
    }

    fn quat(&mut self) -> Result<Quat, i32> {
        Ok(Quat::new(
            self.f32()?,
            self.f32()?,
            self.f32()?,
            self.f32()?,
        ))
    }

    fn transform(&mut self) -> Result<Transform, i32> {
        Ok(Transform::new(self.v3()?, self.quat()?))
    }

    fn m3(&mut self) -> Result<M3, i32> {
        Ok(M3::from_cols(self.v3()?, self.v3()?, self.v3()?))
    }

    fn aabb(&mut self) -> Result<Aabb, i32> {
        Ok(Aabb::new(self.v3()?, self.v3()?))
    }

    fn hull_build(&mut self) -> Result<HullBuild, i32> {
        let vc = self.count(12)?;
        let mut verts = Vec::with_capacity(vc);
        for _ in 0..vc {
            verts.push(self.v3()?);
        }
        let fc = self.count(8)?;
        let mut faces = Vec::with_capacity(fc);
        for _ in 0..fc {
            faces.push(Face {
                first: self.i32()?,
                count: self.i32()?,
            });
        }
        let fvc = self.count(4)?;
        let mut face_verts = Vec::with_capacity(fvc);
        for _ in 0..fvc {
            face_verts.push(self.i32()?);
        }
        let pc = self.count(16)?;
        let mut planes = Vec::with_capacity(pc);
        for _ in 0..pc {
            planes.push(self.f4()?);
        }
        let ec = self.count(16)?;
        let mut edges = Vec::with_capacity(ec);
        for _ in 0..ec {
            edges.push(Edge {
                v1: self.i32()?,
                v2: self.i32()?,
                f1: self.i32()?,
                f2: self.i32()?,
            });
        }
        Ok(HullBuild {
            verts,
            faces,
            face_verts,
            planes,
            edges,
        })
    }

    fn local_manifold(&mut self) -> Result<LocalManifold, i32> {
        let normal = self.v3()?;
        let count = self.u32()? as usize;
        if count > 4 {
            return Err(LOOM_PHYSICS_ERR_PROTOCOL);
        }
        let mut m = LocalManifold {
            normal,
            ..LocalManifold::default()
        };
        for _ in 0..count {
            let p = self.v3()?;
            let sep = self.f32()?;
            let id = self.u32()?;
            m.add(p, sep, id);
        }
        Ok(m)
    }

    fn proxy_spec(&mut self) -> Result<ProxySpec, i32> {
        match self.u8()? {
            0 => Ok(ProxySpec::Point {
                p: self.v3()?,
                radius: self.f32()?,
            }),
            1 => Ok(ProxySpec::Segment {
                a: self.v3()?,
                b: self.v3()?,
                radius: self.f32()?,
            }),
            2 => Ok(ProxySpec::Triangle {
                a: self.v3()?,
                b: self.v3()?,
                c: self.v3()?,
            }),
            3 => Ok(ProxySpec::Box { half: self.v3()? }),
            4 => {
                let n = self.count(12)?;
                if n == 0 || n > MAX_POLY_VERTICES {
                    return Err(LOOM_PHYSICS_ERR_PROTOCOL);
                }
                let mut verts = Vec::with_capacity(n);
                for _ in 0..n {
                    verts.push(self.v3()?);
                }
                let radius = self.f32()?;
                let size = self.f32()?;
                let shift = self.v3()?;
                Ok(ProxySpec::Verts {
                    verts,
                    radius,
                    size,
                    shift,
                })
            }
            _ => Err(LOOM_PHYSICS_ERR_PROTOCOL),
        }
    }

    fn count(&mut self, min_elem_bytes: usize) -> Result<usize, i32> {
        let n = self.u32()? as usize;
        if min_elem_bytes > 0 && n > self.remaining() / min_elem_bytes {
            return Err(LOOM_PHYSICS_ERR_PROTOCOL);
        }
        Ok(n)
    }

    fn string(&mut self) -> Result<String, i32> {
        let len = self.count(1)?;
        let bytes = self.take(len)?;
        std::str::from_utf8(bytes)
            .map(str::to_owned)
            .map_err(|_| LOOM_PHYSICS_ERR_PROTOCOL)
    }

    fn limits(&mut self) -> Result<Limits, i32> {
        Ok(Limits {
            max_bodies: self.u32()? as usize,
            max_joints: self.u32()? as usize,
            max_triangles: self.u32()? as usize,
            max_hull_points: self.u32()? as usize,
            max_extent: self.f32()?,
            max_restitution: self.f32()?,
            max_events_per_step: self.u32()? as usize,
            step_budget_ms: self.f64()?,
            watchdog_steps: self.u32()? as usize,
        })
    }

    fn world_def(&mut self) -> Result<WorldDef, i32> {
        Ok(WorldDef {
            gravity: self.v3()?,
            contact_hertz: self.f32()?,
            contact_damping_ratio: self.f32()?,
            joint_hertz: self.f32()?,
            joint_damping_ratio: self.f32()?,
            contact_push_max_velocity: self.f32()?,
            restitution_threshold: self.f32()?,
            max_linear_speed: self.f32()?,
            sleep_threshold: self.f32()?,
            time_to_sleep: self.f32()?,
            enable_sleep: self.bool()?,
            enable_continuous: self.bool()?,
            workers: self.u32()? as usize,
            parallel_solve_bundles: self.u32()? as usize,
            limits: self.limits()?,
        })
    }

    fn body_def(&mut self) -> Result<BodyDef, i32> {
        let body_type = match self.u8()? {
            0 => BodyType::Static,
            1 => BodyType::Kinematic,
            2 => BodyType::Dynamic,
            _ => return Err(LOOM_PHYSICS_ERR_PROTOCOL),
        };
        let position = self.v3()?;
        let rotation = self.quat()?;
        let linear_velocity = self.v3()?;
        let angular_velocity = self.v3()?;
        let linear_damping = self.f32()?;
        let angular_damping = self.f32()?;
        let gravity_scale = self.f32()?;
        let flags = self.u8()?;
        let user_data = self.i32()?;
        Ok(BodyDef {
            body_type,
            position,
            rotation,
            linear_velocity,
            angular_velocity,
            linear_damping,
            angular_damping,
            gravity_scale,
            bullet: (flags & 1) != 0,
            fixed_rotation: (flags & 2) != 0,
            awake: (flags & 4) != 0,
            sleep_enabled: (flags & 8) != 0,
            user_data,
        })
    }

    fn shape_def(&mut self) -> Result<ShapeDef, i32> {
        let density = self.f32()?;
        let friction = self.f32()?;
        let restitution = self.f32()?;
        let flags = self.u8()?;
        let category = self.u32()?;
        let mask = self.u32()?;
        let position = self.v3()?;
        let rotation = self.quat()?;
        let user_data = self.i32()?;
        Ok(ShapeDef {
            density,
            friction,
            restitution,
            is_sensor: (flags & 1) != 0,
            enable_events: (flags & 2) != 0,
            category,
            mask,
            position,
            rotation,
            user_data,
        })
    }

    fn geometry(&mut self) -> Result<Geometry, i32> {
        match self.u8()? {
            0 => Ok(Geometry::Sphere {
                radius: self.f32()?,
            }),
            1 => Ok(Geometry::Box {
                half_extents: self.v3()?,
            }),
            2 => Ok(Geometry::Capsule {
                half_height: self.f32()?,
                radius: self.f32()?,
            }),
            3 => {
                let n = self.count(12)?;
                let mut points = Vec::with_capacity(n);
                for _ in 0..n {
                    points.push(self.v3()?);
                }
                Ok(Geometry::Hull { points })
            }
            4 => {
                let vn = self.count(12)?;
                let mut vertices = Vec::with_capacity(vn);
                for _ in 0..vn {
                    vertices.push(self.v3()?);
                }
                let in_count = self.count(4)?;
                let mut indices = Vec::with_capacity(in_count);
                for _ in 0..in_count {
                    indices.push(self.i32()?);
                }
                Ok(Geometry::Mesh { vertices, indices })
            }
            5 => {
                let rows = self.u32()? as usize;
                let columns = self.u32()? as usize;
                let cell_size = self.v3()?;
                let hn = self.count(4)?;
                let mut heights = Vec::with_capacity(hn);
                for _ in 0..hn {
                    heights.push(self.f32()?);
                }
                Ok(Geometry::Heightfield {
                    heights,
                    rows,
                    columns,
                    cell_size,
                })
            }
            _ => Err(LOOM_PHYSICS_ERR_PROTOCOL),
        }
    }

    fn query_shape(&mut self) -> Result<QueryShape, i32> {
        match self.u8()? {
            0 => Ok(QueryShape::Sphere {
                radius: self.f32()?,
            }),
            1 => Ok(QueryShape::Box {
                half_extents: self.v3()?,
            }),
            2 => Ok(QueryShape::Capsule {
                half_height: self.f32()?,
                radius: self.f32()?,
            }),
            _ => Err(LOOM_PHYSICS_ERR_PROTOCOL),
        }
    }

    fn joint_def(&mut self) -> Result<JointDef, i32> {
        let joint_type = match self.u8()? {
            0 => JointType::Ball,
            1 => JointType::Hinge,
            2 => JointType::Fixed,
            3 => JointType::Slider,
            4 => JointType::Distance,
            5 => JointType::Wheel,
            _ => return Err(LOOM_PHYSICS_ERR_PROTOCOL),
        };
        let body_a = self.i32()?;
        let body_b = self.i32()?;
        let flags = self.u8()?;
        let world_anchor = if (flags & 1) != 0 {
            Some(self.v3()?)
        } else {
            None
        };
        let world_anchor_b = if (flags & 2) != 0 {
            Some(self.v3()?)
        } else {
            None
        };
        let world_axis = if (flags & 4) != 0 {
            Some(self.v3()?)
        } else {
            None
        };
        let local_anchor_a = self.v3()?;
        let local_anchor_b = self.v3()?;
        let local_axis_a = self.v3()?;
        let lower = self.f32()?;
        let upper = self.f32()?;
        let motor_speed = self.f32()?;
        let max_motor_force = self.f32()?;
        let hertz = self.f32()?;
        let damping_ratio = self.f32()?;
        let length = self.f32()?;
        Ok(JointDef {
            joint_type,
            body_a,
            body_b,
            world_anchor,
            world_anchor_b,
            world_axis,
            local_anchor_a,
            local_anchor_b,
            local_axis_a,
            collide_connected: (flags & 8) != 0,
            enable_limit: (flags & 16) != 0,
            lower,
            upper,
            enable_motor: (flags & 32) != 0,
            motor_speed,
            max_motor_force,
            enable_spring: (flags & 64) != 0,
            hertz,
            damping_ratio,
            length,
        })
    }

    fn particle_kind(&mut self) -> Result<ParticleKind, i32> {
        match self.u8()? {
            0 => Ok(ParticleKind::Soft),
            1 => Ok(ParticleKind::Rope),
            2 => Ok(ParticleKind::Chain),
            3 => Ok(ParticleKind::Cloth),
            4 => Ok(ParticleKind::Fluid),
            5 => Ok(ParticleKind::Particles),
            _ => Err(LOOM_PHYSICS_ERR_PROTOCOL),
        }
    }

    fn particle_body_spec(&mut self) -> Result<ParticleBodySpec, i32> {
        let kind = self.particle_kind()?;
        let center = self.v3()?;
        let size = self.v3()?;
        let count = self.u32()? as usize;
        let flags = self.u8()?;
        let pressure = self.f32()?;
        let compressibility = self.f32()?;
        let minimum_measure = self.f32()?;
        let stiffness = self.f32()?;
        let tear_ratio = self.f32()?;
        let damping = self.f32()?;
        let velocity = self.v3()?;
        let seed = self.u64()?;
        Ok(ParticleBodySpec {
            kind,
            center,
            size,
            count,
            is_3d: (flags & 1) != 0,
            pressure,
            compressibility,
            minimum_measure,
            stiffness,
            tear_ratio,
            damping,
            pinned: (flags & 2) != 0,
            velocity,
            seed,
        })
    }

    fn particle_collider(&mut self) -> Result<ParticleCollider, i32> {
        let center = self.v3()?;
        let half = self.v3()?;
        let rotation = self.quat()?;
        let rounded = self.f32()?;
        let category = self.u32()?;
        let mask = self.u32()?;
        let flags = self.u8()?;
        Ok(ParticleCollider {
            center,
            half,
            rotation,
            rounded,
            category,
            mask,
            one_way: (flags & 1) != 0,
            is_3d: (flags & 2) != 0,
        })
    }

    fn surface_source(&mut self) -> Result<SurfaceSource, i32> {
        match self.u8()? {
            0 => Ok(SurfaceSource::Handle(self.u64()?)),
            1 => {
                let is_3d = self.bool()?;
                let category = self.u32()?;
                let mask = self.u32()?;
                let p_count = self.count(12)?;
                let mut positions = Vec::with_capacity(p_count);
                for _ in 0..p_count {
                    positions.push(self.v3()?);
                }
                let t_count = self.count(12)?;
                let mut triangles = Vec::with_capacity(t_count);
                for _ in 0..t_count {
                    let a = self.u32()? as usize;
                    let b = self.u32()? as usize;
                    let c = self.u32()? as usize;
                    if a >= positions.len() || b >= positions.len() || c >= positions.len() {
                        return Err(LOOM_PHYSICS_ERR_PROTOCOL);
                    }
                    triangles.push([a, b, c]);
                }
                Ok(SurfaceSource::Inline {
                    is_3d,
                    category,
                    mask,
                    positions,
                    triangles,
                })
            }
            _ => Err(LOOM_PHYSICS_ERR_PROTOCOL),
        }
    }
}

struct Writer<'a> {
    buf: &'a mut Vec<u8>,
}

impl<'a> Writer<'a> {
    fn new(buf: &'a mut Vec<u8>) -> Self {
        Self { buf }
    }

    fn points(&mut self, values: &[V3]) {
        self.u32(values.len() as u32);
        let start = self.buf.len();
        self.buf.resize(start + values.len() * 12, 0);
        for (slot, p) in self.buf[start..].chunks_exact_mut(12).zip(values) {
            slot[..4].copy_from_slice(&p.x.to_le_bytes());
            slot[4..8].copy_from_slice(&p.y.to_le_bytes());
            slot[8..].copy_from_slice(&p.z.to_le_bytes());
        }
    }

    fn u8(&mut self, v: u8) {
        self.buf.push(v);
    }

    fn bool(&mut self, v: bool) {
        self.buf.push(u8::from(v));
    }

    fn u32(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    fn i32(&mut self, v: i32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    fn u64(&mut self, v: u64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    fn f32(&mut self, v: f32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    fn f64(&mut self, v: f64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    fn v3(&mut self, v: V3) {
        self.f32(v.x);
        self.f32(v.y);
        self.f32(v.z);
    }

    fn f4(&mut self, v: F4) {
        self.f32(v.0[0]);
        self.f32(v.0[1]);
        self.f32(v.0[2]);
        self.f32(v.0[3]);
    }

    fn quat(&mut self, q: Quat) {
        self.f32(q.x);
        self.f32(q.y);
        self.f32(q.z);
        self.f32(q.w);
    }

    fn transform(&mut self, xf: Transform) {
        self.v3(xf.p);
        self.quat(xf.q);
    }

    fn m3(&mut self, m: M3) {
        self.v3(m.cols[0]);
        self.v3(m.cols[1]);
        self.v3(m.cols[2]);
    }

    fn aabb(&mut self, b: Aabb) {
        self.v3(b.lower);
        self.v3(b.upper);
    }

    fn mass_data(&mut self, m: MassData) {
        self.f32(m.mass);
        self.v3(m.center);
        self.m3(m.inertia);
    }

    fn hull_build(&mut self, build: &HullBuild) {
        self.u32(build.verts.len() as u32);
        for &v in &build.verts {
            self.v3(v);
        }
        self.u32(build.faces.len() as u32);
        for f in &build.faces {
            self.i32(f.first);
            self.i32(f.count);
        }
        self.u32(build.face_verts.len() as u32);
        for &fv in &build.face_verts {
            self.i32(fv);
        }
        self.u32(build.planes.len() as u32);
        for &p in &build.planes {
            self.f4(p);
        }
        self.u32(build.edges.len() as u32);
        for e in &build.edges {
            self.i32(e.v1);
            self.i32(e.v2);
            self.i32(e.f1);
            self.i32(e.f2);
        }
    }

    fn local_manifold(&mut self, m: &LocalManifold) {
        self.v3(m.normal);
        let count = m.count.min(4);
        self.u32(count as u32);
        for i in 0..count {
            let pt = m.point(i);
            self.v3(pt.p);
            self.f32(pt.separation);
            self.u32(pt.id);
        }
    }

    fn str(&mut self, s: &str) {
        let bytes = s.as_bytes();
        self.u32(bytes.len() as u32);
        self.buf.extend_from_slice(bytes);
    }
}

pub enum HeightfieldUpdate {
    None,
    Sparse(Vec<(usize, f32)>),
    Full(Vec<f32>),
}

pub enum TestStateMutation {
    IslandParent { body: i32, parent: i32 },
    SleepTime { body: i32, time: f32 },
    BodyVelocity { body: i32, v4: F4, w4: F4 },
}

enum ProxySpec {
    Point {
        p: V3,
        radius: f32,
    },
    Segment {
        a: V3,
        b: V3,
        radius: f32,
    },
    Triangle {
        a: V3,
        b: V3,
        c: V3,
    },
    Box {
        half: V3,
    },
    Verts {
        verts: Vec<V3>,
        radius: f32,
        size: f32,
        shift: V3,
    },
}

impl ProxySpec {
    fn is_valid(&self) -> bool {
        match self {
            Self::Point { p, radius } => finite_v3(*p) && radius.is_finite() && *radius >= 0.0,
            Self::Segment { a, b, radius } => {
                finite_v3(*a) && finite_v3(*b) && radius.is_finite() && *radius >= 0.0
            }
            Self::Triangle { a, b, c } => finite_v3(*a) && finite_v3(*b) && finite_v3(*c),
            Self::Box { half } => {
                finite_v3(*half) && half.x >= 0.0 && half.y >= 0.0 && half.z >= 0.0
            }
            Self::Verts {
                verts,
                radius,
                size,
                shift,
            } => {
                !verts.is_empty()
                    && verts.len() <= MAX_POLY_VERTICES
                    && verts.iter().all(|&v| finite_v3(v))
                    && radius.is_finite()
                    && *radius >= 0.0
                    && size.is_finite()
                    && finite_v3(*shift)
            }
        }
    }

    fn as_proxy(&self) -> Proxy<'_> {
        match self {
            Self::Point { p, radius } => Proxy::point(*p, *radius),
            Self::Segment { a, b, radius } => Proxy::segment(*a, *b, *radius),
            Self::Triangle { a, b, c } => Proxy::triangle(*a, *b, *c),
            Self::Box { half } => Proxy::from_box(*half),
            Self::Verts {
                verts,
                radius,
                size,
                shift,
            } => Proxy::from_verts(verts, verts.len(), *radius, *size, *shift),
        }
    }
}

fn finite_v3(v: V3) -> bool {
    v.x.is_finite() && v.y.is_finite() && v.z.is_finite()
}

fn finite_f4(v: F4) -> bool {
    v.0[0].is_finite() && v.0[1].is_finite() && v.0[2].is_finite() && v.0[3].is_finite()
}

fn finite_xf(xf: Transform) -> bool {
    finite_v3(xf.p)
        && xf.q.x.is_finite()
        && xf.q.y.is_finite()
        && xf.q.z.is_finite()
        && xf.q.w.is_finite()
}

fn unpack_sat_cache(feature_bits: u32, pose: Transform) -> SatCache {
    SatCache {
        feature: ((feature_bits >> 28) & 0xF) as u8,
        index_a: ((feature_bits >> 14) & 0x3FFF) as i16,
        index_b: (feature_bits & 0x3FFF) as i16,
        flip: 0,
        pose,
    }
}

fn pack_sat_cache(cache: &SatCache) -> u32 {
    (((cache.feature as u32) & 0xF) << 28)
        | ((((cache.index_a.max(0)) as u32) & 0x3FFF) << 14)
        | (((cache.index_b.max(0)) as u32) & 0x3FFF)
}

fn world_geometry_rows(world: &World) -> GeometryRows<'_> {
    GeometryRows {
        verts: &world.poly_verts,
        planes: &world.poly_planes,
        faces: &world.poly_faces,
        face_verts: &world.poly_face_verts,
        edges: &world.poly_edges,
    }
}

pub enum WorldCommand {
    SetDef(WorldDef),
    SetWatchdog {
        enabled: bool,
        paused: bool,
        resume: bool,
    },
    SetProfiling(bool),
    CreateBody(BodyDef),
    DestroyBody(i32),
    SetMass {
        body: i32,
        mass: Option<f32>,
        inertia: Option<V3>,
    },
    SetTransform {
        body: i32,
        position: V3,
        rotation: Quat,
    },
    SetLinearVelocity {
        body: i32,
        velocity: V3,
    },
    SetAngularVelocity {
        body: i32,
        velocity: V3,
    },
    ApplyLinearImpulse {
        body: i32,
        impulse: V3,
        point: Option<V3>,
    },
    ApplyAngularImpulse {
        body: i32,
        impulse: V3,
    },
    ApplyForce {
        body: i32,
        force: V3,
        point: Option<V3>,
    },
    ApplyTorque {
        body: i32,
        torque: V3,
    },
    Wake(i32),
    Sleep(i32),
    AddShape {
        body: i32,
        geometry: Geometry,
        def: ShapeDef,
    },
    AddShapes {
        body: i32,
        shapes: Vec<(Geometry, ShapeDef)>,
    },
    AddHeightfieldPrepared {
        body: i32,
        columns: usize,
        rows: usize,
        step: f32,
        heights: Vec<f32>,
        cell: V3,
        def: ShapeDef,
        initial_ranges: Option<Vec<[f32; 2]>>,
    },
    RefitHeightfield {
        shapes: Vec<i32>,
        update: HeightfieldUpdate,
    },
    CreateJoint(JointDef),
    DestroyJoint(i32),
    SetMotorSpeed {
        joint: i32,
        speed: f32,
    },
    Step {
        dt: f32,
        substeps: usize,
        snapshot_flags: u32,
    },
    GetSnapshot(u32),
    SleepIslands(f32),
    RayCastClosest {
        from: V3,
        to: V3,
        mask: u32,
    },
    Overlap {
        shape: QueryShape,
        at: Transform,
        mask: u32,
    },
    ShapeCast {
        shape: QueryShape,
        from: Transform,
        translation: V3,
        mask: u32,
        ignoring_separating_initial_hits: bool,
        ignoring_body: i32,
    },
    ParticleColliders {
        limit: usize,
        include_sensors: bool,
    },
    HingeAngle(i32),
    SliderTranslation(i32),
    MemoryReport,
    ContactImpulse {
        shape_a: i32,
        shape_b: i32,
    },
    InverseAngularMass {
        body: i32,
        axis: V3,
    },
    ShapeAabb {
        shape: i32,
        body_xf: Transform,
    },
    SceneGround(f32),
    SceneTower {
        height: usize,
        half: f32,
        x: f32,
    },
    ScenePyramid {
        rows: usize,
        half: f32,
    },
    SceneSquarePyramid {
        levels: usize,
        half: f32,
    },
    SceneHeightfieldGround {
        cells: usize,
        size: f32,
    },
    SceneWalls {
        half: f32,
        height: f32,
    },
    SceneMixed {
        count: usize,
        seed: u64,
        area: f32,
    },
    InspectWorld,
    AddPoly {
        build: HullBuild,
        is_box: bool,
    },
    AddTriangle {
        body: i32,
        a: V3,
        b: V3,
        c: V3,
        def: ShapeDef,
    },
    ShapeMass(i32),
    ListedContacts(i32),
    ContactEndsContacts {
        body: i32,
        limit: u32,
    },
    MutateTestState(TestStateMutation),
    CollidePolys {
        poly_a: i32,
        poly_b: i32,
        xf: Transform,
        cache_feature: u32,
        cache_pose: Transform,
        terrain: bool,
    },
    SegmentPoly {
        s0: V3,
        s1: V3,
        r_a: f32,
        poly_b: i32,
        xf: Transform,
        terrain: bool,
    },
    TriangleEdges {
        p: V3,
        q: V3,
        r: V3,
        center: V3,
        poly_idx: i32,
        face_sep: f32,
    },
    TransformTriangleAndCollide {
        a: V3,
        b: V3,
        c: V3,
        front: F4,
        xf_tri: Transform,
        poly_a: i32,
        xf_ab: Transform,
        cache_feature: u32,
        cache_pose: Transform,
        terrain: bool,
    },
}

pub enum SurfaceSource {
    Handle(u64),
    Inline {
        is_3d: bool,
        category: u32,
        mask: u32,
        positions: Vec<V3>,
        triangles: Vec<[usize; 3]>,
    },
}

pub enum DeformableCommand {
    Step {
        substeps: u32,
        gravity: V3,
        per_particle_accel: Option<Vec<V3>>,
        obstacles: Vec<ParticleCollider>,
        surfaces: Vec<SurfaceSource>,
        filter_masks: bool,
        rect_clamp: Option<[f32; 4]>,
        track_sensors: bool,
        sensors: Vec<ParticleSensor>,
    },
    SetParams {
        gravity_scale: f32,
        category: u32,
        mask: u32,
    },
    Rotate {
        rotation: Quat,
        pivot: V3,
    },
    Wake,
    MoveBy(V3),
    Kick {
        velocity: V3,
        replacing: bool,
    },
    BeginGrab {
        point: V3,
        reach: f32,
    },
    UpdateGrab(Option<V3>),
    Raycast {
        from: V3,
        to: V3,
    },
    GetSnapshot,
    Clone,
    StepBegin {
        gravity: V3,
        per_particle_accel: Option<Vec<V3>>,
    },
    StepIter {
        iteration: u32,
        pressure_lambda: f32,
        apply_projected: Option<Vec<V3>>,
    },
    StepFinish {
        apply_projected: Option<Vec<V3>>,
    },
    GetVelocities,
}

pub fn world_create(input: &[u8], kernels: Kernels) -> Result<u64, i32> {
    let def = if input.is_empty() {
        WorldDef::default()
    } else {
        let mut r = Reader::new(input);
        let d = r.world_def()?;
        r.finish()?;
        d
    };
    let mut world = Box::new(World::new(def));
    world.solver_ws.kernels = kernels;
    let session = WorldSession {
        world,
        step_records: None,
        last_out: Vec::new(),
    };
    let mut table = worlds().lock().map_err(|_| LOOM_PHYSICS_ERR_PANIC)?;
    Ok(table.insert(session))
}

pub fn world_destroy(handle: u64) -> i32 {
    let Ok(mut table) = worlds().lock() else {
        return LOOM_PHYSICS_ERR_PANIC;
    };
    if table.remove(handle) {
        LOOM_PHYSICS_OK
    } else {
        LOOM_PHYSICS_ERR_INVALID_HANDLE
    }
}

pub fn decode_world_batch(input: &[u8]) -> Result<Vec<WorldCommand>, i32> {
    let mut r = Reader::new(input);
    let count = r.count(1)?;
    let mut cmds = Vec::with_capacity(count.min(4096));
    for _ in 0..count {
        let op = r.u8()?;
        let cmd = match op {
            WORLD_OP_SET_DEF => WorldCommand::SetDef(r.world_def()?),
            WORLD_OP_SET_WATCHDOG => WorldCommand::SetWatchdog {
                enabled: r.bool()?,
                paused: r.bool()?,
                resume: r.bool()?,
            },
            WORLD_OP_SET_PROFILING => WorldCommand::SetProfiling(r.bool()?),
            WORLD_OP_CREATE_BODY => WorldCommand::CreateBody(r.body_def()?),
            WORLD_OP_DESTROY_BODY => WorldCommand::DestroyBody(r.i32()?),
            WORLD_OP_SET_MASS => {
                let body = r.i32()?;
                let flags = r.u8()?;
                let mass = if (flags & 1) != 0 {
                    Some(r.f32()?)
                } else {
                    None
                };
                let inertia = if (flags & 2) != 0 {
                    Some(r.v3()?)
                } else {
                    None
                };
                WorldCommand::SetMass {
                    body,
                    mass,
                    inertia,
                }
            }
            WORLD_OP_SET_TRANSFORM => WorldCommand::SetTransform {
                body: r.i32()?,
                position: r.v3()?,
                rotation: r.quat()?,
            },
            WORLD_OP_SET_LINEAR_VELOCITY => WorldCommand::SetLinearVelocity {
                body: r.i32()?,
                velocity: r.v3()?,
            },
            WORLD_OP_SET_ANGULAR_VELOCITY => WorldCommand::SetAngularVelocity {
                body: r.i32()?,
                velocity: r.v3()?,
            },
            WORLD_OP_APPLY_LINEAR_IMPULSE => {
                let body = r.i32()?;
                let impulse = r.v3()?;
                let point = if r.bool()? { Some(r.v3()?) } else { None };
                WorldCommand::ApplyLinearImpulse {
                    body,
                    impulse,
                    point,
                }
            }
            WORLD_OP_APPLY_ANGULAR_IMPULSE => WorldCommand::ApplyAngularImpulse {
                body: r.i32()?,
                impulse: r.v3()?,
            },
            WORLD_OP_APPLY_FORCE => {
                let body = r.i32()?;
                let force = r.v3()?;
                let point = if r.bool()? { Some(r.v3()?) } else { None };
                WorldCommand::ApplyForce { body, force, point }
            }
            WORLD_OP_APPLY_TORQUE => WorldCommand::ApplyTorque {
                body: r.i32()?,
                torque: r.v3()?,
            },
            WORLD_OP_WAKE => WorldCommand::Wake(r.i32()?),
            WORLD_OP_SLEEP => WorldCommand::Sleep(r.i32()?),
            WORLD_OP_ADD_SHAPE => WorldCommand::AddShape {
                body: r.i32()?,
                geometry: r.geometry()?,
                def: r.shape_def()?,
            },
            WORLD_OP_ADD_SHAPES => {
                let body = r.i32()?;
                let n = r.count(1)?;
                let mut shapes = Vec::with_capacity(n.min(4096));
                for _ in 0..n {
                    shapes.push((r.geometry()?, r.shape_def()?));
                }
                WorldCommand::AddShapes { body, shapes }
            }
            WORLD_OP_ADD_HEIGHTFIELD_PREPARED => {
                let body = r.i32()?;
                let columns = r.u32()? as usize;
                let rows = r.u32()? as usize;
                let step = r.f32()?;
                let hn = r.count(4)?;
                let mut heights = Vec::with_capacity(hn);
                for _ in 0..hn {
                    heights.push(r.f32()?);
                }
                let cell = r.v3()?;
                let def = r.shape_def()?;
                let rn = r.count(8)?;
                let initial_ranges = if rn == 0 {
                    None
                } else {
                    let mut ranges = Vec::with_capacity(rn);
                    for _ in 0..rn {
                        ranges.push([r.f32()?, r.f32()?]);
                    }
                    Some(ranges)
                };
                WorldCommand::AddHeightfieldPrepared {
                    body,
                    columns,
                    rows,
                    step,
                    heights,
                    cell,
                    def,
                    initial_ranges,
                }
            }
            WORLD_OP_REFIT_HEIGHTFIELD => {
                let sn = r.count(4)?;
                let mut shapes = Vec::with_capacity(sn);
                for _ in 0..sn {
                    shapes.push(r.i32()?);
                }
                let update = match r.u8()? {
                    0 => HeightfieldUpdate::None,
                    1 => {
                        let en = r.count(8)?;
                        let mut edits = Vec::with_capacity(en);
                        for _ in 0..en {
                            edits.push((r.u32()? as usize, r.f32()?));
                        }
                        HeightfieldUpdate::Sparse(edits)
                    }
                    2 => {
                        let hn = r.count(4)?;
                        let mut heights = Vec::with_capacity(hn);
                        for _ in 0..hn {
                            heights.push(r.f32()?);
                        }
                        HeightfieldUpdate::Full(heights)
                    }
                    _ => return Err(LOOM_PHYSICS_ERR_PROTOCOL),
                };
                WorldCommand::RefitHeightfield { shapes, update }
            }
            WORLD_OP_CREATE_JOINT => WorldCommand::CreateJoint(r.joint_def()?),
            WORLD_OP_DESTROY_JOINT => WorldCommand::DestroyJoint(r.i32()?),
            WORLD_OP_SET_MOTOR_SPEED => WorldCommand::SetMotorSpeed {
                joint: r.i32()?,
                speed: r.f32()?,
            },
            WORLD_OP_STEP => WorldCommand::Step {
                dt: r.f32()?,
                substeps: r.u32()?.min(MAX_WORLD_SUBSTEPS) as usize,
                snapshot_flags: r.u32()?,
            },
            WORLD_OP_GET_SNAPSHOT => WorldCommand::GetSnapshot(r.u32()?),
            WORLD_OP_SLEEP_ISLANDS => WorldCommand::SleepIslands(r.f32()?),
            WORLD_OP_RAY_CAST_CLOSEST => WorldCommand::RayCastClosest {
                from: r.v3()?,
                to: r.v3()?,
                mask: r.u32()?,
            },
            WORLD_OP_OVERLAP => WorldCommand::Overlap {
                shape: r.query_shape()?,
                at: r.transform()?,
                mask: r.u32()?,
            },
            WORLD_OP_SHAPE_CAST => WorldCommand::ShapeCast {
                shape: r.query_shape()?,
                from: r.transform()?,
                translation: r.v3()?,
                mask: r.u32()?,
                ignoring_separating_initial_hits: (r.u8()? & 1) != 0,
                ignoring_body: r.i32()?,
            },
            WORLD_OP_PARTICLE_COLLIDERS => WorldCommand::ParticleColliders {
                limit: r.u32()? as usize,
                include_sensors: r.bool()?,
            },
            WORLD_OP_HINGE_ANGLE => WorldCommand::HingeAngle(r.i32()?),
            WORLD_OP_SLIDER_TRANSLATION => WorldCommand::SliderTranslation(r.i32()?),
            WORLD_OP_MEMORY_REPORT => WorldCommand::MemoryReport,
            WORLD_OP_CONTACT_IMPULSE => WorldCommand::ContactImpulse {
                shape_a: r.i32()?,
                shape_b: r.i32()?,
            },
            WORLD_OP_INVERSE_ANGULAR_MASS => WorldCommand::InverseAngularMass {
                body: r.i32()?,
                axis: r.v3()?,
            },
            WORLD_OP_SHAPE_AABB => WorldCommand::ShapeAabb {
                shape: r.i32()?,
                body_xf: r.transform()?,
            },
            WORLD_OP_SCENE_GROUND => WorldCommand::SceneGround(r.f32()?),
            WORLD_OP_SCENE_TOWER => WorldCommand::SceneTower {
                height: r.u32()? as usize,
                half: r.f32()?,
                x: r.f32()?,
            },
            WORLD_OP_SCENE_PYRAMID => WorldCommand::ScenePyramid {
                rows: r.u32()? as usize,
                half: r.f32()?,
            },
            WORLD_OP_SCENE_SQUARE_PYRAMID => WorldCommand::SceneSquarePyramid {
                levels: r.u32()? as usize,
                half: r.f32()?,
            },
            WORLD_OP_SCENE_HEIGHTFIELD_GROUND => WorldCommand::SceneHeightfieldGround {
                cells: r.u32()? as usize,
                size: r.f32()?,
            },
            WORLD_OP_SCENE_WALLS => WorldCommand::SceneWalls {
                half: r.f32()?,
                height: r.f32()?,
            },
            WORLD_OP_SCENE_MIXED => WorldCommand::SceneMixed {
                count: r.u32()? as usize,
                seed: r.u64()?,
                area: r.f32()?,
            },
            WORLD_OP_INSPECT_WORLD => WorldCommand::InspectWorld,
            WORLD_OP_ADD_POLY => WorldCommand::AddPoly {
                build: r.hull_build()?,
                is_box: r.bool()?,
            },
            WORLD_OP_ADD_TRIANGLE => WorldCommand::AddTriangle {
                body: r.i32()?,
                a: r.v3()?,
                b: r.v3()?,
                c: r.v3()?,
                def: r.shape_def()?,
            },
            WORLD_OP_SHAPE_MASS => WorldCommand::ShapeMass(r.i32()?),
            WORLD_OP_LISTED_CONTACTS => WorldCommand::ListedContacts(r.i32()?),
            WORLD_OP_CONTACT_ENDS_CONTACTS => WorldCommand::ContactEndsContacts {
                body: r.i32()?,
                limit: r.u32()?,
            },
            WORLD_OP_MUTATE_TEST_STATE => {
                let mutation = match r.u8()? {
                    1 => TestStateMutation::IslandParent {
                        body: r.i32()?,
                        parent: r.i32()?,
                    },
                    2 => TestStateMutation::SleepTime {
                        body: r.i32()?,
                        time: r.f32()?,
                    },
                    3 => TestStateMutation::BodyVelocity {
                        body: r.i32()?,
                        v4: r.f4()?,
                        w4: r.f4()?,
                    },
                    _ => return Err(LOOM_PHYSICS_ERR_PROTOCOL),
                };
                WorldCommand::MutateTestState(mutation)
            }
            WORLD_OP_COLLIDE_POLYS => WorldCommand::CollidePolys {
                poly_a: r.i32()?,
                poly_b: r.i32()?,
                xf: r.transform()?,
                cache_feature: r.u32()?,
                cache_pose: r.transform()?,
                terrain: r.bool()?,
            },
            WORLD_OP_SEGMENT_POLY => WorldCommand::SegmentPoly {
                s0: r.v3()?,
                s1: r.v3()?,
                r_a: r.f32()?,
                poly_b: r.i32()?,
                xf: r.transform()?,
                terrain: r.bool()?,
            },
            WORLD_OP_TRIANGLE_EDGES => WorldCommand::TriangleEdges {
                p: r.v3()?,
                q: r.v3()?,
                r: r.v3()?,
                center: r.v3()?,
                poly_idx: r.i32()?,
                face_sep: r.f32()?,
            },
            WORLD_OP_TRANSFORM_TRIANGLE_AND_COLLIDE => WorldCommand::TransformTriangleAndCollide {
                a: r.v3()?,
                b: r.v3()?,
                c: r.v3()?,
                front: r.f4()?,
                xf_tri: r.transform()?,
                poly_a: r.i32()?,
                xf_ab: r.transform()?,
                cache_feature: r.u32()?,
                cache_pose: r.transform()?,
                terrain: r.bool()?,
            },
            _ => return Err(LOOM_PHYSICS_ERR_PROTOCOL),
        };
        cmds.push(cmd);
    }
    r.finish()?;
    Ok(cmds)
}

pub fn world_exec_decoded(
    handle: u64,
    decoded: Result<Vec<WorldCommand>, i32>,
    emit: impl FnOnce(&[u8]) -> i32,
) -> i32 {
    run_world(handle, decoded, |bytes, _, _| emit(bytes))
}

pub fn world_update(handle: u64, input: &[u8], output: &mut [u8]) -> usize {
    let mut length = 0;
    run_world(handle, decode_world_batch(input), |bytes, records, dirty| {
        length = bytes.len();
        if let Some(out) = output.get_mut(..length) {
            out[..records.start].copy_from_slice(&bytes[..records.start]);
            if !dirty.is_empty() {
                let changed = records.start + dirty.start..records.start + dirty.end;
                out[changed.clone()].copy_from_slice(&bytes[changed]);
            }
            out[records.end..].copy_from_slice(&bytes[records.end..]);
        }
        LOOM_PHYSICS_OK
    });
    length
}

fn run_world(
    handle: u64,
    decoded: Result<Vec<WorldCommand>, i32>,
    emit: impl FnOnce(&[u8], Range<usize>, Range<usize>) -> i32,
) -> i32 {
    let session_arc = {
        let Ok(table) = worlds().lock() else {
            return LOOM_PHYSICS_ERR_PANIC;
        };
        match table.get(handle) {
            Some(s) => s,
            None => return LOOM_PHYSICS_ERR_INVALID_HANDLE,
        }
    };
    let cmds = match decoded {
        Ok(c) => c,
        Err(code) => return code,
    };
    let Ok(mut session) = session_arc.lock() else {
        return LOOM_PHYSICS_ERR_PANIC;
    };
    let WorldSession {
        world,
        last_out,
        step_records,
    } = &mut *session;
    let previous = step_records.take();
    let mut overlap_buf = Vec::new();
    let mut w = Writer::new(last_out);
    let count = cmds.len();
    if let [edits @ .., WorldCommand::Step {
        dt,
        substeps,
        snapshot_flags: SNAP_ALL,
    }] = cmds.as_slice()
        && edits.iter().all(|cmd| edited_body(cmd).is_some())
    {
        let (dt, substeps) = (*dt, *substeps);
        let mut dirty = world.sims.len() * BODY_BYTES..0;
        for cmd in cmds.into_iter().take(count - 1) {
            let body = edited_body(&cmd);
            execute_world_cmd(world, cmd, &mut overlap_buf, &mut w);
            if let (Some(range), Some(id)) = (&previous, body)
                && world.is_valid(id)
                && !world.is_awake(id)
            {
                update_body(world, &mut w.buf[range.clone()], id, &mut dirty);
            }
        }
        let before = world.step_count;
        world.step(dt, substeps);
        let reusable = previous.filter(|_| world.step_count != before);
        let records = write_step_snapshot(world, reusable.as_ref(), count, &mut w, &mut dirty);
        let kept = reusable.filter(|range| *range == records);
        *step_records = Some(records);
        return match kept {
            Some(range) => emit(last_out, range, dirty),
            None => emit(last_out, 0..0, 0..0),
        };
    }
    w.buf.clear();
    w.u32(count as u32);
    for cmd in cmds {
        execute_world_cmd(world, cmd, &mut overlap_buf, &mut w);
    }
    emit(last_out, 0..0, 0..0)
}

pub fn world_read_out(handle: u64, emit: impl FnOnce(&[u8]) -> i32) -> i32 {
    let session_arc = {
        let Ok(table) = worlds().lock() else {
            return LOOM_PHYSICS_ERR_PANIC;
        };
        match table.get(handle) {
            Some(s) => s,
            None => return LOOM_PHYSICS_ERR_INVALID_HANDLE,
        }
    };
    let Ok(session) = session_arc.lock() else {
        return LOOM_PHYSICS_ERR_PANIC;
    };
    emit(&session.last_out)
}

fn execute_world_cmd(
    world: &mut World,
    cmd: WorldCommand,
    overlap_buf: &mut Vec<i32>,
    w: &mut Writer<'_>,
) {
    match cmd {
        WorldCommand::SetDef(def) => world.set_def(def),
        WorldCommand::SetWatchdog {
            enabled,
            paused,
            resume,
        } => {
            world.watchdog.enabled = enabled;
            if resume {
                world.watchdog.resume();
            } else {
                world.watchdog.paused = paused;
            }
        }
        WorldCommand::SetProfiling(enabled) => world.profiling = enabled,
        WorldCommand::CreateBody(def) => {
            let id = world.create_body(def);
            w.i32(id);
            write_admission_err(world, id < 0, w);
        }
        WorldCommand::DestroyBody(id) => world.destroy_body(id),
        WorldCommand::SetMass {
            body,
            mass,
            inertia,
        } => world.set_mass(body, mass, inertia),
        WorldCommand::SetTransform {
            body,
            position,
            rotation,
        } => world.set_transform(body, position, rotation),
        WorldCommand::SetLinearVelocity { body, velocity } => {
            world.set_linear_velocity(body, velocity);
        }
        WorldCommand::SetAngularVelocity { body, velocity } => {
            world.set_angular_velocity(body, velocity);
        }
        WorldCommand::ApplyLinearImpulse {
            body,
            impulse,
            point,
        } => world.apply_linear_impulse(body, impulse, point),
        WorldCommand::ApplyAngularImpulse { body, impulse } => {
            world.apply_angular_impulse(body, impulse);
        }
        WorldCommand::ApplyForce { body, force, point } => {
            world.apply_force(body, force, point);
        }
        WorldCommand::ApplyTorque { body, torque } => world.apply_torque(body, torque),
        WorldCommand::Wake(id) => world.wake(id),
        WorldCommand::Sleep(id) => world.sleep(id),
        WorldCommand::AddShape {
            body,
            geometry,
            def,
        } => {
            let id = world.add_shape(body, &geometry, def);
            w.i32(id);
            write_admission_err(world, id < 0, w);
        }
        WorldCommand::AddShapes { body, shapes } => {
            let ids = world.add_shapes(body, &shapes);
            let failed = ids.iter().any(|&id| id < 0);
            w.u32(ids.len() as u32);
            for id in ids {
                w.i32(id);
            }
            write_admission_err(world, failed, w);
        }
        WorldCommand::AddHeightfieldPrepared {
            body,
            columns,
            rows,
            step,
            heights,
            cell,
            def,
            initial_ranges,
        } => {
            let samples = Arc::new(RwLock::new(HeightSamples::new(heights, columns, rows, step)));
            let ids = world.add_heightfield(
                body,
                samples,
                cell,
                def,
                initial_ranges.as_deref(),
            );
            let failed = ids.is_empty();
            w.u32(ids.len() as u32);
            for id in ids {
                w.i32(id);
            }
            write_admission_err(world, failed, w);
        }
        WorldCommand::RefitHeightfield { shapes, update } => {
            apply_heightfield_update(world, &shapes, update);
            for shape_id in shapes {
                world.refit_heightfield(shape_id);
            }
        }
        WorldCommand::CreateJoint(def) => {
            let id = world.create_joint(def);
            w.i32(id);
            write_admission_err(world, id < 0, w);
        }
        WorldCommand::DestroyJoint(id) => world.destroy_joint(id),
        WorldCommand::SetMotorSpeed { joint, speed } => world.set_motor_speed(joint, speed),
        WorldCommand::Step {
            dt,
            substeps,
            snapshot_flags,
        } => {
            world.step(dt, substeps);
            write_world_snapshot(world, snapshot_flags, w);
        }
        WorldCommand::GetSnapshot(snapshot_flags) => {
            write_world_snapshot(world, snapshot_flags, w);
        }
        WorldCommand::SleepIslands(dt) => world.sleep_islands(dt),
        WorldCommand::RayCastClosest { from, to, mask } => {
            if let Some(hit) = world.ray_cast_closest(from, to, mask) {
                w.bool(true);
                w.i32(hit.shape);
                w.i32(hit.body);
                w.v3(hit.point);
                w.v3(hit.normal);
                w.f32(hit.fraction);
            } else {
                w.bool(false);
            }
        }
        WorldCommand::Overlap { shape, at, mask } => {
            world.overlap(shape, at, mask, overlap_buf);
            w.u32(overlap_buf.len() as u32);
            for &id in overlap_buf.iter() {
                w.i32(id);
            }
        }
        WorldCommand::ShapeCast {
            shape,
            from,
            translation,
            mask,
            ignoring_separating_initial_hits,
            ignoring_body,
        } => {
            let hit = world.shape_cast_filtered(
                shape,
                from,
                translation,
                mask,
                ignoring_separating_initial_hits,
                ignoring_body,
            );
            if let Some(h) = hit {
                w.bool(true);
                w.i32(h.shape);
                w.i32(h.body);
                w.v3(h.point);
                w.v3(h.normal);
                w.f32(h.fraction);
            } else {
                w.bool(false);
            }
        }
        WorldCommand::ParticleColliders {
            limit,
            include_sensors,
        } => {
            let items = world.particle_colliders(limit, include_sensors);
            w.u32(items.len() as u32);
            for item in items {
                w.transform(item.pose);
                w.v3(item.half);
                w.f32(item.radius);
                w.u32(item.category);
                w.u32(item.mask);
                w.bool(item.sensor);
                w.i32(item.body);
            }
        }
        WorldCommand::HingeAngle(joint) => w.f32(world.hinge_angle(joint)),
        WorldCommand::SliderTranslation(joint) => w.f32(world.slider_translation(joint)),
        WorldCommand::MemoryReport => {
            let report = world.memory_report();
            w.u32(report.len() as u32);
            for (name, bytes) in report {
                w.str(name);
                w.u64(bytes as u64);
            }
        }
        WorldCommand::ContactImpulse { shape_a, shape_b } => {
            let ev = ContactEvent {
                shape_a,
                shape_b,
                ..ContactEvent::default()
            };
            w.f32(world.contact_impulse(ev));
        }
        WorldCommand::InverseAngularMass { body, axis } => {
            w.f32(world.inverse_angular_mass(body, axis));
        }
        WorldCommand::ShapeAabb { shape, body_xf } => {
            if shape >= 0
                && (shape as usize) < world.shapes.len()
                && (world.shapes[shape as usize].flags & ShapeFlags::ALIVE) != 0
            {
                let aabb = world.shape_aabb(shape, body_xf);
                w.v3(aabb.lower);
                w.v3(aabb.upper);
            } else {
                w.v3(V3::ZERO);
                w.v3(V3::ZERO);
            }
        }
        WorldCommand::SceneGround(half_size) => {
            w.i32(Scenes::ground(world, half_size));
        }
        WorldCommand::SceneTower { height, half, x } => {
            let ids = Scenes::tower(world, height, half, x);
            write_i32_vec(&ids, w);
        }
        WorldCommand::ScenePyramid { rows, half } => {
            let ids = Scenes::pyramid(world, rows, half);
            write_i32_vec(&ids, w);
        }
        WorldCommand::SceneSquarePyramid { levels, half } => {
            let ids = Scenes::square_pyramid(world, levels, half);
            write_i32_vec(&ids, w);
        }
        WorldCommand::SceneHeightfieldGround { cells, size } => {
            w.i32(Scenes::heightfield_ground(world, cells, size));
        }
        WorldCommand::SceneWalls { half, height } => Scenes::walls(world, half, height),
        WorldCommand::SceneMixed { count, seed, area } => {
            let ids = Scenes::mixed(world, count, seed, area);
            write_i32_vec(&ids, w);
        }
        WorldCommand::InspectWorld => {
            write_world_inspection(world, w);
        }
        WorldCommand::AddPoly { build, is_box } => {
            let faces_valid = build.faces.iter().all(|f| {
                f.first >= 0
                    && f.count >= 3
                    && (f.first as usize)
                        .checked_add(f.count as usize)
                        .is_some_and(|end| end <= build.face_verts.len())
            });
            let id = if faces_valid {
                world.add_poly(&build, is_box)
            } else {
                -1
            };
            w.i32(id);
        }
        WorldCommand::AddTriangle { body, a, b, c, def } => {
            w.i32(world.add_triangle(body, a, b, c, def));
        }
        WorldCommand::ShapeMass(shape_id) => {
            let mass = if shape_id >= 0
                && (shape_id as usize) < world.shapes.len()
                && (world.shapes[shape_id as usize].flags & ShapeFlags::ALIVE) != 0
            {
                world.shape_mass(shape_id)
            } else {
                MassData::default()
            };
            w.mass_data(mass);
        }
        WorldCommand::ListedContacts(body_id) => {
            let found = if body_id >= 0 && (body_id as usize) < world.contact_ends.body_count() {
                world.listed_contacts(body_id)
            } else {
                None
            };
            if let Some(ids) = found {
                w.bool(true);
                write_i32_vec(&ids, w);
            } else {
                w.bool(false);
            }
        }
        WorldCommand::ContactEndsContacts { body, limit } => {
            let lim = if limit == u32::MAX {
                usize::MAX
            } else {
                limit as usize
            };
            let found = if body >= 0 && (body as usize) < world.contact_ends.body_count() {
                world.contact_ends.contacts_of(body, lim)
            } else {
                None
            };
            if let Some(ids) = found {
                w.bool(true);
                write_i32_vec(&ids, w);
            } else {
                w.bool(false);
            }
        }
        WorldCommand::MutateTestState(mutation) => match mutation {
            TestStateMutation::IslandParent { body, parent } => {
                if body >= 0 && (body as usize) < world.sims.len() {
                    world.island_parent.resize(world.sims.len());
                    world.island_parent.set_parent(body, parent);
                }
            }
            TestStateMutation::SleepTime { body, time } => {
                if body >= 0 && (body as usize) < world.sims.len() {
                    world.sims[body as usize].sleep_time = time;
                }
            }
            TestStateMutation::BodyVelocity { body, v4, w4 } => {
                if body >= 0 && (body as usize) < world.states.len() {
                    world.states[body as usize].v4 = v4;
                    world.states[body as usize].w4 = w4;
                }
            }
        },
        WorldCommand::CollidePolys {
            poly_a,
            poly_b,
            xf,
            cache_feature,
            cache_pose,
            terrain,
        } => {
            if poly_a >= 0
                && (poly_a as usize) < world.polys.len()
                && poly_b >= 0
                && (poly_b as usize) < world.polys.len()
                && finite_xf(xf)
                && finite_xf(cache_pose)
            {
                let rows = world_geometry_rows(world);
                let pa = &world.polys[poly_a as usize];
                let pb = &world.polys[poly_b as usize];
                let mut scratch = Scratch::new();
                if terrain {
                    scratch.load(pa, rows);
                }
                let mut cache = unpack_sat_cache(cache_feature, cache_pose);
                let m = Collide::polys(pa, pb, rows, xf, &mut scratch, &mut cache, terrain);
                w.u32(pack_sat_cache(&cache));
                w.transform(cache.pose);
                w.local_manifold(&m);
            } else {
                w.u32(0);
                w.transform(Transform::IDENTITY);
                w.local_manifold(&LocalManifold::default());
            }
        }
        WorldCommand::SegmentPoly {
            s0,
            s1,
            r_a,
            poly_b,
            xf,
            terrain,
        } => {
            if poly_b >= 0
                && (poly_b as usize) < world.polys.len()
                && finite_v3(s0)
                && finite_v3(s1)
                && r_a.is_finite()
                && finite_xf(xf)
            {
                let rows = world_geometry_rows(world);
                let pb = &world.polys[poly_b as usize];
                let view = rows.view(pb);
                let mut scratch = Scratch::new();
                let m = Collide::segment_poly(s0, s1, r_a, view, xf, &mut scratch, terrain);
                w.local_manifold(&m);
            } else {
                w.local_manifold(&LocalManifold::default());
            }
        }
        WorldCommand::TriangleEdges {
            p,
            q,
            r,
            center,
            poly_idx,
            face_sep,
        } => {
            if poly_idx >= 0
                && (poly_idx as usize) < world.polys.len()
                && finite_v3(p)
                && finite_v3(q)
                && finite_v3(r)
                && finite_v3(center)
                && face_sep.is_finite()
            {
                let rows = world_geometry_rows(world);
                let poly = &world.polys[poly_idx as usize];
                let mut scratch = Scratch::new();
                scratch.load(poly, rows);
                let tri = TriangleLanes::new(p, q, r);
                let (sep, axis, i, j) =
                    Collide::triangle_edges(p, q, r, center, poly, face_sep, &tri, &scratch.sweep);
                w.f32(sep);
                w.v3(axis);
                w.i32(i);
                w.i32(j);
            } else {
                w.f32(f32::NEG_INFINITY);
                w.v3(V3::ZERO);
                w.i32(-1);
                w.i32(-1);
            }
        }
        WorldCommand::TransformTriangleAndCollide {
            a,
            b,
            c,
            front,
            xf_tri,
            poly_a,
            xf_ab,
            cache_feature,
            cache_pose,
            terrain,
        } => {
            if poly_a >= 0
                && (poly_a as usize) < world.polys.len()
                && finite_v3(a)
                && finite_v3(b)
                && finite_v3(c)
                && finite_f4(front)
                && finite_xf(xf_tri)
                && finite_xf(xf_ab)
                && finite_xf(cache_pose)
            {
                let rows = world_geometry_rows(world);
                let hull = &world.polys[poly_a as usize];
                let tri = PolyData {
                    v_start: 0,
                    v_count: 3,
                    plane_start: 0,
                    f_count: 2,
                    face_start: 0,
                    e_start: 0,
                    e_count: 3,
                    flat: true,
                    is_box: false,
                    center_and_radius: F4::from_v3((a + b + c) / 3.0, 0.0),
                };
                let mut scratch = Scratch::new();
                scratch.load(hull, rows);
                scratch.transform_triangle(a, b, c, front, xf_tri);
                let mut cache = unpack_sat_cache(cache_feature, cache_pose);
                let m = Collide::polys(hull, &tri, rows, xf_ab, &mut scratch, &mut cache, terrain);
                w.u32(pack_sat_cache(&cache));
                w.transform(cache.pose);
                w.local_manifold(&m);
            } else {
                w.u32(0);
                w.transform(Transform::IDENTITY);
                w.local_manifold(&LocalManifold::default());
            }
        }
    }
}

fn write_world_inspection(world: &mut World, w: &mut Writer<'_>) {
    w.u32(world.sims.len() as u32);
    for sim in &world.sims {
        w.v3(sim.c);
        w.quat(sim.q);
        w.v3(sim.c0);
        w.v3(sim.local_center);
        w.m3(sim.inv_inertia_local);
        w.f32(sim.mass);
        w.f32(sim.inv_mass);
        w.f32(sim.sleep_time);
        w.f32(sim.min_extent);
        w.f32(sim.max_extent);
        w.u8(sim.body_type as u8);
        w.i32(sim.first_shape);
    }

    w.u32(world.states.len() as u32);
    for st in &world.states {
        w.f4(st.v4);
        w.f4(st.w4);
    }

    w.u32(world.shapes.len() as u32);
    for sh in &world.shapes {
        w.i32(sh.next);
        w.u8(sh.kind as u8);
        w.u8(sh.flags);
        w.i32(sh.poly);
        w.f32(sh.density);
        w.aabb(sh.fat);
        w.transform(sh.world_transform);
        w.aabb(sh.tight);
    }

    w.u32(world.polys.len() as u32);
    for p in &world.polys {
        w.i32(p.v_start);
        w.i32(p.v_count);
        w.i32(p.plane_start);
        w.i32(p.f_count);
        w.i32(p.face_start);
        w.i32(p.e_start);
        w.i32(p.e_count);
        w.bool(p.flat);
        w.bool(p.is_box);
        w.f4(p.center_and_radius);
    }

    w.u32(world.poly_verts.len() as u32);
    for &v in &world.poly_verts {
        w.v3(v);
    }

    w.u32(world.poly_planes.len() as u32);
    for &p in &world.poly_planes {
        w.f4(p);
    }

    w.u32(world.contacts.len() as u32);
    for c in &world.contacts {
        w.i32(c.shape_a);
        w.i32(c.shape_b);
        w.i32(c.body_a);
        w.i32(c.body_b);
        w.u8(c.flags);
        let mcount = c.manifold.count.clamp(0, 4);
        w.i32(mcount);
        for j in 0..(mcount as usize) {
            let pt = c.manifold.point(j);
            w.v3(pt.anchor_b);
            w.f32(pt.separation);
            w.f32(pt.normal_impulse);
            w.u32(pt.id);
        }
    }

    w.u32(world.joints.len() as u32);
    for j in &world.joints {
        w.bool(j.alive);
        w.i32(j.body_a);
        w.i32(j.body_b);
        w.bool(j.motor_enabled);
    }

    w.u32(world.joint_ws.joint_bundles.len() as u32);
    for b in &world.joint_ws.joint_bundles {
        for &jid in &b.joint {
            w.i32(jid);
        }
        w.i32(b.lanes);
    }

    write_i32_vec(&world.awake, w);
    write_i32_vec(&world.fast, w);
    write_i32_vec(&world.move_buffer, w);
    write_i32_vec(&world.solved_contacts, w);
    w.bool(world.lists_contacts());

    let n = world.sims.len();
    w.u32(n as u32);
    if world.island_parent.bytes() == 0 {
        for _ in 0..n {
            w.i32(-1);
        }
    } else {
        world.island_parent.resize(n);
        for i in 0..n {
            w.i32(world.island_parent.parent(i as i32));
        }
    }

    w.u32(world.heightfields.len() as u32);
    for slot in &world.heightfields {
        if let Some((patch, _)) = slot {
            w.bool(true);
            w.aabb(patch.bounds);
        } else {
            w.bool(false);
        }
    }
}

fn write_i32_vec(ids: &[i32], w: &mut Writer<'_>) {
    w.u32(ids.len() as u32);
    for &id in ids {
        w.i32(id);
    }
}

fn write_admission_err(world: &World, include: bool, w: &mut Writer<'_>) {
    if include {
        if let Some(msg) = &world.last_admission_error {
            w.str(msg);
            return;
        }
    }
    w.u32(0);
}

fn apply_heightfield_update(world: &World, shapes: &[i32], update: HeightfieldUpdate) {
    if matches!(update, HeightfieldUpdate::None) {
        return;
    }
    let samples_arc = shapes.iter().find_map(|&id| {
        if id < 0 {
            return None;
        }
        let sh = world.shapes.get(id as usize)?;
        if (sh.flags & ShapeFlags::ALIVE) == 0 || sh.kind != ShapeKind::Heightfield {
            return None;
        }
        let entry = world.heightfields.get(sh.poly as usize)?.as_ref()?;
        Some(Arc::clone(&entry.1))
    });
    let Some(samples_arc) = samples_arc else {
        return;
    };
    let Ok(mut guard) = samples_arc.write() else {
        return;
    };
    match update {
        HeightfieldUpdate::None => {}
        HeightfieldUpdate::Sparse(edits) => {
            for (idx, h) in edits {
                guard.set_height(h, idx);
            }
        }
        HeightfieldUpdate::Full(heights) => {
            let len = heights.len().min(guard.heights.len());
            for (idx, &h) in heights.iter().take(len).enumerate() {
                guard.set_height(h, idx);
            }
        }
    }
}

const USER_DATA_OFFSET: usize = 1 + 37 * 4;
const BODY_BYTES: usize = USER_DATA_OFFSET + 8;

fn edited_body(cmd: &WorldCommand) -> Option<i32> {
    use WorldCommand::*;
    match *cmd {
        SetMass { body, .. }
        | SetTransform { body, .. }
        | SetLinearVelocity { body, .. }
        | SetAngularVelocity { body, .. }
        | ApplyLinearImpulse { body, .. }
        | ApplyAngularImpulse { body, .. }
        | ApplyForce { body, .. }
        | ApplyTorque { body, .. }
        | Wake(body)
        | Sleep(body) => Some(body),
        _ => None,
    }
}

fn write_step_snapshot(
    world: &World,
    previous: Option<&Range<usize>>,
    count: usize,
    w: &mut Writer<'_>,
    dirty: &mut Range<usize>,
) -> Range<usize> {
    w.buf.truncate(previous.map_or(0, |r| r.end));
    let end = w.buf.len();
    w.u32(count as u32);
    write_snapshot_header(world, SNAP_ALL, w);
    let start = w.buf.len() - end;
    w.buf.copy_within(end.., 0);
    if previous.is_some_and(|r| r.start == start) {
        w.buf.truncate(end);
        if !world.awake.is_empty() {
            update_bodies(world, &mut w.buf[start..], dirty);
        }
    } else {
        w.buf.truncate(start);
        write_records(world, SNAP_ALL, w);
    }
    let records = start..w.buf.len();
    write_snapshot_tail(world, SNAP_ALL, w);
    records
}

fn update_bodies(world: &World, records: &mut [u8], dirty: &mut Range<usize>) {
    if world.awake.len() == world.sims.len() {
        *dirty = 0..world.sims.len() * BODY_BYTES;
        for (i, slot) in records[..dirty.end].chunks_exact_mut(BODY_BYTES).enumerate() {
            slot.copy_from_slice(&body_record(world, i));
        }
        return;
    }
    let contacts = world.solved_contacts.iter().map(|&id| {
        let c = &world.contacts[id as usize];
        [c.body_a, c.body_b]
    });
    let joints = world.joint_ws.active_joints.iter().map(|&id| {
        let j = &world.joints[id as usize];
        [j.body_a, j.body_b]
    });
    let sleeping = contacts.chain(joints).flatten().filter(|&id| {
        !world.is_awake(id) && world.sims[id as usize].is_dynamic()
    });
    for body in world.awake.iter().copied().chain(sleeping) {
        update_body(world, records, body, dirty);
    }
}

fn update_body(world: &World, records: &mut [u8], body: i32, dirty: &mut Range<usize>) {
    let i = body as usize;
    let offset = i * BODY_BYTES;
    dirty.start = dirty.start.min(offset);
    dirty.end = dirty.end.max(offset + BODY_BYTES);
    records[offset..offset + BODY_BYTES].copy_from_slice(&body_record(world, i));
}

fn write_world_snapshot(world: &World, flags: u32, w: &mut Writer<'_>) {
    write_snapshot_header(world, flags, w);
    write_records(world, flags, w);
    write_snapshot_tail(world, flags, w);
}

fn write_snapshot_header(world: &World, flags: u32, w: &mut Writer<'_>) {
    w.u32(flags);
    w.u32(world.sims.len() as u32);
    w.u32(world.body_count as u32);
    w.u32(world.awake_body_count as u32);
    w.u32(world.joint_count as u32);
    w.u32(world.contact_count() as u32);
    w.u32(world.touching_contact_count() as u32);
    w.u64(world.step_count as u64);
    let mut world_flags: u8 = 0;
    if world.is_sleeping() {
        world_flags |= 1;
    }
    if world.watchdog.paused {
        world_flags |= 2;
    }
    if world.watchdog.enabled {
        world_flags |= 4;
    }
    if world.profiling {
        world_flags |= 8;
    }
    if world.lists_contacts() {
        world_flags |= 16;
    }
    w.u8(world_flags);
    let memory_bytes = if (flags & SNAP_MEMORY) != 0 {
        world.memory_bytes() as u64
    } else {
        0
    };
    w.u64(memory_bytes);
    w.f64(world.profile.pairs);
    w.f64(world.profile.collide);
    w.f64(world.profile.solve);
    w.f64(world.profile.finalize);
    w.f64(world.profile.continuous);
    w.f64(world.profile.sleep);
    w.f64(world.profile.total);
    match &world.last_admission_error {
        Some(err) => w.str(err),
        None => w.u32(0),
    }
}

fn body_record(world: &World, i: usize) -> [u8; BODY_BYTES] {
    let sim = &world.sims[i];
    let st = &world.states[i];
    let sf = st.flags();
    let mut bf: u8 = 0;
    if (sf & BodyFlags::ALIVE) != 0 {
        bf |= 1;
    }
    if (sf & BodyFlags::AWAKE) != 0 {
        bf |= 2;
    }
    bf |= ((sim.body_type as u8) & 3) << 2;
    if (sf & BodyFlags::BULLET) != 0 {
        bf |= 16;
    }
    if (sf & BodyFlags::FIXED_ROTATION) != 0 {
        bf |= 32;
    }
    if (sf & BodyFlags::SLEEP_ENABLED) != 0 {
        bf |= 64;
    }
    let origin = sim.origin();
    let previous = sim.c0 - rotate(sim.q0, sim.local_center);
    let v = st.v();
    let omega = st.w();
    let iw = world_inertia(sim.q, sim.inv_inertia_local);
    let values = [
        origin.x, origin.y, origin.z,
        previous.x, previous.y, previous.z,
        sim.q.x, sim.q.y, sim.q.z, sim.q.w,
        sim.q0.x, sim.q0.y, sim.q0.z, sim.q0.w,
        v.x, v.y, v.z,
        omega.x, omega.y, omega.z,
        sim.c.x, sim.c.y, sim.c.z,
        sim.c0.x, sim.c0.y, sim.c0.z,
        sim.local_center.x, sim.local_center.y, sim.local_center.z,
        sim.mass, sim.inv_mass,
        iw.cols[0].x, iw.cols[0].y, iw.cols[0].z,
        iw.cols[1].y, iw.cols[1].z, iw.cols[2].z,
    ];
    let mut record = [0; BODY_BYTES];
    record[0] = bf;
    record[1..USER_DATA_OFFSET].copy_from_slice(values.map(f32::to_le_bytes).as_flattened());
    record[USER_DATA_OFFSET..].copy_from_slice(&(sim.user_data as i64).to_le_bytes());
    record
}

fn write_records(world: &World, flags: u32, w: &mut Writer<'_>) {
    if (flags & SNAP_BODIES) != 0 {
        let end = w.buf.len() + world.sims.len() * BODY_BYTES;
        if end > w.buf.capacity() {
            w.buf.reserve(end.next_power_of_two() - w.buf.len());
        }
        for i in 0..world.sims.len() {
            w.buf.extend_from_slice(&body_record(world, i));
        }
    }

    if (flags & SNAP_SHAPES) != 0 {
        w.u32(world.shapes.len() as u32);
        for sh in &world.shapes {
            let mut sf: u8 = 0;
            if (sh.flags & ShapeFlags::ALIVE) != 0 {
                sf |= 1;
            }
            if (sh.flags & ShapeFlags::SENSOR) != 0 {
                sf |= 2;
            }
            if (sh.flags & ShapeFlags::EVENTS) != 0 {
                sf |= 4;
            }
            w.u8(sf);
            w.i32(sh.body);
            w.i32(sh.user_data);
        }
    }
}

fn write_snapshot_tail(world: &World, flags: u32, w: &mut Writer<'_>) {
    if (flags & SNAP_JOINTS) != 0 {
        w.u32(world.joints.len() as u32);
        for (idx, jt) in world.joints.iter().enumerate() {
            let mut jf: u8 = u8::from(jt.alive);
            jf |= ((jt.joint_type as u8) & 7) << 1;
            w.u8(jf);
            let id = idx as i32;
            if jt.alive {
                w.f32(world.joint_impulse(id));
                let measure = match jt.joint_type {
                    JointType::Hinge => world.hinge_angle(id),
                    JointType::Slider => world.slider_translation(id),
                    _ => 0.0,
                };
                w.f32(measure);
            } else {
                w.f32(0.0);
                w.f32(0.0);
            }
        }
    }

    if (flags & SNAP_EVENTS) != 0 {
        w.u32(world.begin_events.len() as u32);
        for &ev in &world.begin_events {
            write_contact_event(ev, w);
            w.f32(world.contact_impulse(ev));
        }
        w.u32(world.end_events.len() as u32);
        for &ev in &world.end_events {
            write_contact_event(ev, w);
        }
        w.u32(world.sensor_begin_events.len() as u32);
        for &ev in &world.sensor_begin_events {
            write_contact_event(ev, w);
            w.bool(world.is_sensor(ev.shape_a));
        }
        w.u32(world.sensor_end_events.len() as u32);
        for &ev in &world.sensor_end_events {
            write_contact_event(ev, w);
            w.bool(world.is_sensor(ev.shape_a));
        }
    }

    if (flags & SNAP_TOUCHING) != 0 {
        let mask = ContactFlags::TOUCHING | ContactFlags::SENSOR;
        let touching_count = world
            .contacts
            .iter()
            .filter(|c| (c.flags & mask) == ContactFlags::TOUCHING && c.manifold.count > 0)
            .count();
        w.u32(touching_count as u32);
        for c in &world.contacts {
            if (c.flags & mask) != ContactFlags::TOUCHING || c.manifold.count <= 0 {
                continue;
            }
            let mut impulse: f32 = 0.0;
            let mut anchor = V3::ZERO;
            let mcount = c.manifold.count as usize;
            for j in 0..mcount {
                let pt = c.manifold.point(j);
                impulse += pt.max_normal_impulse;
                anchor += pt.anchor_a;
            }
            anchor /= mcount as f32;
            let point = world.sims[c.body_a as usize].c + anchor;
            let any_awake = world.is_awake(c.body_a) || world.is_awake(c.body_b);
            w.i32(c.body_a);
            w.i32(c.body_b);
            w.v3(c.manifold.normal);
            w.v3(point);
            w.f32(impulse);
            w.bool(any_awake);
        }
    }
}

fn write_contact_event(ev: ContactEvent, w: &mut Writer<'_>) {
    w.i32(ev.shape_a);
    w.i32(ev.shape_b);
    w.i32(ev.body_a);
    w.i32(ev.body_b);
    w.v3(ev.point);
    w.v3(ev.normal);
    w.f32(ev.speed);
}

fn compute_pinned_mask(spec: ParticleBodySpec, particle_count: usize) -> Vec<bool> {
    let mut pinned = vec![false; particle_count];
    if !spec.pinned || particle_count == 0 {
        return pinned;
    }
    match spec.kind {
        ParticleKind::Rope | ParticleKind::Chain => {
            pinned[0] = true;
        }
        ParticleKind::Cloth => {
            let clamped = spec.count.clamp(4, ParticleBody::MAX_PARTICLES);
            let columns = (clamped as f32).sqrt() as usize;
            pinned[0] = true;
            if columns > 0 && columns - 1 < particle_count {
                pinned[columns - 1] = true;
            }
        }
        _ => {}
    }
    pinned
}

pub fn decode_deformable_spec(input: &[u8]) -> Result<ParticleBodySpec, i32> {
    let mut r = Reader::new(input);
    let spec = r.particle_body_spec()?;
    r.finish()?;
    Ok(spec)
}

pub fn deformable_create_decoded(spec: ParticleBodySpec, emit: impl FnOnce(&[u8])) -> u64 {
    let body = ParticleBody::from_spec(spec);
    let pinned = compute_pinned_mask(spec, body.positions.len());
    let mut last_out = Vec::new();
    {
        let mut w = Writer::new(&mut last_out);
        write_deformable_full_snapshot(&body, &mut w);
    }
    emit(&last_out);
    let session = DeformableSession {
        body,
        pinned,
        tracker: ParticleSensorTracker::new(),
        sensor_keys: HashMap::new(),
        last_out,
    };
    let Ok(mut table) = deformables().lock() else {
        return 0;
    };
    table.insert(session)
}

pub fn deformable_destroy(handle: u64) -> i32 {
    let Ok(mut table) = deformables().lock() else {
        return LOOM_PHYSICS_ERR_PANIC;
    };
    if table.remove(handle) {
        LOOM_PHYSICS_OK
    } else {
        LOOM_PHYSICS_ERR_INVALID_HANDLE
    }
}

pub fn decode_deformable_batch(input: &[u8]) -> Result<Vec<DeformableCommand>, i32> {
    let mut r = Reader::new(input);
    let count = r.count(1)?;
    let mut cmds = Vec::with_capacity(count.min(4096));
    for _ in 0..count {
        let op = r.u8()?;
        let cmd = match op {
            DEFORM_OP_STEP => {
                let substeps = r.u32()?.min(MAX_DEFORM_SUBSTEPS);
                let gravity = r.v3()?;
                let per_particle_accel = if r.bool()? {
                    let an = r.count(12)?;
                    let mut acc = Vec::with_capacity(an);
                    for _ in 0..an {
                        acc.push(r.v3()?);
                    }
                    Some(acc)
                } else {
                    None
                };
                let obs_count = r.count(53)?;
                let mut obstacles = Vec::with_capacity(obs_count);
                for _ in 0..obs_count {
                    obstacles.push(r.particle_collider()?);
                }
                let surf_count = r.count(1)?;
                let mut surfaces = Vec::with_capacity(surf_count.min(4096));
                for _ in 0..surf_count {
                    surfaces.push(r.surface_source()?);
                }
                let filter_masks = r.bool()?;
                let rect_clamp = if r.bool()? {
                    Some([r.f32()?, r.f32()?, r.f32()?, r.f32()?])
                } else {
                    None
                };
                let track_sensors = r.bool()?;
                let sensor_count = r.count(61)?;
                let mut sensors = Vec::with_capacity(sensor_count);
                for _ in 0..sensor_count {
                    let key = r.i32()?;
                    let name = r.string()?;
                    let shape = r.particle_collider()?;
                    sensors.push(ParticleSensor::new(key, name, shape));
                }
                DeformableCommand::Step {
                    substeps,
                    gravity,
                    per_particle_accel,
                    obstacles,
                    surfaces,
                    filter_masks,
                    rect_clamp,
                    track_sensors,
                    sensors,
                }
            }
            DEFORM_OP_SET_PARAMS => DeformableCommand::SetParams {
                gravity_scale: r.f32()?,
                category: r.u32()?,
                mask: r.u32()?,
            },
            DEFORM_OP_ROTATE => DeformableCommand::Rotate {
                rotation: r.quat()?,
                pivot: r.v3()?,
            },
            DEFORM_OP_WAKE => DeformableCommand::Wake,
            DEFORM_OP_MOVE_BY => DeformableCommand::MoveBy(r.v3()?),
            DEFORM_OP_KICK => DeformableCommand::Kick {
                velocity: r.v3()?,
                replacing: r.bool()?,
            },
            DEFORM_OP_BEGIN_GRAB => DeformableCommand::BeginGrab {
                point: r.v3()?,
                reach: r.f32()?,
            },
            DEFORM_OP_UPDATE_GRAB => {
                let target = if r.bool()? { Some(r.v3()?) } else { None };
                DeformableCommand::UpdateGrab(target)
            }
            DEFORM_OP_RAYCAST => DeformableCommand::Raycast {
                from: r.v3()?,
                to: r.v3()?,
            },
            DEFORM_OP_GET_SNAPSHOT => DeformableCommand::GetSnapshot,
            DEFORM_OP_CLONE => DeformableCommand::Clone,
            DEFORM_OP_STEP_BEGIN => {
                let gravity = r.v3()?;
                let per_particle_accel = if r.bool()? {
                    let an = r.count(12)?;
                    let mut acc = Vec::with_capacity(an);
                    for _ in 0..an {
                        acc.push(r.v3()?);
                    }
                    Some(acc)
                } else {
                    None
                };
                DeformableCommand::StepBegin {
                    gravity,
                    per_particle_accel,
                }
            }
            DEFORM_OP_STEP_ITER => {
                let iteration = r.u32()?;
                let pressure_lambda = r.f32()?;
                let apply_projected = if r.bool()? {
                    let pn = r.count(12)?;
                    let mut pts = Vec::with_capacity(pn);
                    for _ in 0..pn {
                        pts.push(r.v3()?);
                    }
                    Some(pts)
                } else {
                    None
                };
                DeformableCommand::StepIter {
                    iteration,
                    pressure_lambda,
                    apply_projected,
                }
            }
            DEFORM_OP_STEP_FINISH => {
                let apply_projected = if r.bool()? {
                    let pn = r.count(12)?;
                    let mut pts = Vec::with_capacity(pn);
                    for _ in 0..pn {
                        pts.push(r.v3()?);
                    }
                    Some(pts)
                } else {
                    None
                };
                DeformableCommand::StepFinish { apply_projected }
            }
            DEFORM_OP_GET_VELOCITIES => DeformableCommand::GetVelocities,
            _ => return Err(LOOM_PHYSICS_ERR_PROTOCOL),
        };
        cmds.push(cmd);
    }
    r.finish()?;
    Ok(cmds)
}

fn resolve_surface(src: &SurfaceSource, skip_handle: Option<u64>) -> Option<ParticleSurface> {
    match src {
        SurfaceSource::Handle(other_handle) => {
            if skip_handle == Some(*other_handle) {
                return None;
            }
            let other_arc = {
                let table = deformables().lock().ok()?;
                table.get(*other_handle)?
            };
            let guard = other_arc.lock().ok()?;
            ParticleSurface::new(&guard.body)
        }
        SurfaceSource::Inline {
            is_3d,
            category,
            mask,
            positions,
            triangles,
        } => {
            if positions.len() < 3 {
                return None;
            }
            let mut temp = ParticleBody::new(ParticleKind::Soft, V3::ZERO, V3::splat(1.0), 4);
            temp.is_3d = *is_3d;
            temp.category = *category;
            temp.mask = *mask;
            temp.positions = positions.clone();
            temp.triangles = triangles.clone();
            ParticleSurface::new(&temp)
        }
    }
}

pub fn deformable_exec_decoded(
    handle: u64,
    decoded: Result<Vec<DeformableCommand>, i32>,
    emit: impl FnOnce(&[u8]) -> i32,
) -> i32 {
    let session_arc = {
        let Ok(table) = deformables().lock() else {
            return LOOM_PHYSICS_ERR_PANIC;
        };
        match table.get(handle) {
            Some(s) => s,
            None => return LOOM_PHYSICS_ERR_INVALID_HANDLE,
        }
    };
    let cmds = match decoded {
        Ok(c) => c,
        Err(code) => return code,
    };
    let mut pre_surfaces: Vec<Vec<ParticleSurface>> = Vec::with_capacity(cmds.len());
    for cmd in &cmds {
        if let DeformableCommand::Step { surfaces, .. } = cmd {
            let mut resolved = Vec::with_capacity(surfaces.len());
            for src in surfaces {
                if let Some(surf) = resolve_surface(src, Some(handle)) {
                    resolved.push(surf);
                }
            }
            pre_surfaces.push(resolved);
        } else {
            pre_surfaces.push(Vec::new());
        }
    }
    let Ok(mut session) = session_arc.lock() else {
        return LOOM_PHYSICS_ERR_PANIC;
    };
    let DeformableSession {
        body,
        pinned,
        tracker,
        sensor_keys,
        last_out,
    } = &mut *session;
    last_out.clear();
    let mut w = Writer::new(last_out);
    w.u32(cmds.len() as u32);
    for (cmd, resolved_surfaces) in cmds.into_iter().zip(pre_surfaces.into_iter()) {
        execute_deformable_cmd(body, pinned, tracker, sensor_keys, cmd, resolved_surfaces, &mut w);
    }
    emit(last_out)
}

pub fn deformable_read_out(handle: u64, emit: impl FnOnce(&[u8]) -> i32) -> i32 {
    let session_arc = {
        let Ok(table) = deformables().lock() else {
            return LOOM_PHYSICS_ERR_PANIC;
        };
        match table.get(handle) {
            Some(s) => s,
            None => return LOOM_PHYSICS_ERR_INVALID_HANDLE,
        }
    };
    let Ok(session) = session_arc.lock() else {
        return LOOM_PHYSICS_ERR_PANIC;
    };
    emit(&session.last_out)
}

#[inline(never)]
fn plain_substeps(
    body: &mut ParticleBody,
    gravity: V3,
    substeps: u32,
    [min_x, min_y, max_x, max_y]: [f32; 4],
) -> usize {
    let (lo_x, lo_y) = (min_x + body.radius, min_y + body.radius);
    let hi_x = (max_x - body.radius).max(lo_x);
    let hi_y = (max_y - body.radius).max(lo_y);
    let mut torn = 0;
    for _ in 0..substeps {
        body.step_with(
            gravity,
            |_, _| V3::ZERO,
            |mut point, _, _| {
                point.x = point.x.clamp(lo_x, hi_x);
                point.y = point.y.clamp(lo_y, hi_y);
                point
            },
        );
        torn += body.torn;
    }
    torn
}

fn execute_deformable_cmd(
    body: &mut ParticleBody,
    pinned: &[bool],
    tracker: &mut ParticleSensorTracker,
    sensor_keys: &mut HashMap<String, i32>,
    cmd: DeformableCommand,
    resolved_surfaces: Vec<ParticleSurface>,
    w: &mut Writer<'_>,
) {
    match cmd {
        DeformableCommand::Step {
            substeps,
            gravity,
            per_particle_accel,
            obstacles,
            surfaces: _,
            filter_masks,
            rect_clamp,
            track_sensors,
            sensors,
        } => {
            let filtered_obs: Vec<ParticleCollider> = if filter_masks {
                obstacles
                    .into_iter()
                    .filter(|c| (body.category & c.mask) != 0 && (body.mask & c.category) != 0)
                    .collect()
            } else {
                obstacles
            };
            let filtered_surfs: Vec<ParticleSurface> = if filter_masks {
                resolved_surfaces
                    .into_iter()
                    .filter(|s| (body.category & s.mask) != 0 && (body.mask & s.category) != 0)
                    .collect()
            } else {
                resolved_surfaces
            };
            let obs = ParticleObstacles::new(&filtered_obs, body.radius);
            let has_obs = !filtered_obs.is_empty();
            let has_surfs = !filtered_surfs.is_empty();
            let surfs = ParticleSurfaces::new(filtered_surfs, body.radius);
            let unpinned_indices: Vec<usize> = if per_particle_accel.is_some() {
                (0..body.positions.len())
                    .filter(|&i| !pinned.get(i).copied().unwrap_or(false))
                    .collect()
            } else {
                Vec::new()
            };
            let plain = per_particle_accel.is_none() && !has_obs && !has_surfs;
            let mut total_torn: usize = 0;
            match rect_clamp {
                Some(bounds) if plain => {
                    total_torn = plain_substeps(body, gravity, substeps, bounds);
                }
                _ => {
                    for _ in 0..substeps {
                        let mut cursor: usize = 0;
                        body.step_with(
                            gravity,
                            |_, _| {
                                if let Some(acc) = &per_particle_accel {
                                    let idx = unpinned_indices.get(cursor).copied();
                                    cursor += 1;
                                    idx.and_then(|i| acc.get(i).copied()).unwrap_or(V3::ZERO)
                                } else {
                                    V3::ZERO
                                }
                            },
                            |point, previous, radius| {
                                let mut p = if has_obs {
                                    obs.project(point, previous)
                                } else {
                                    point
                                };
                                if has_surfs {
                                    p = surfs.project(p);
                                }
                                if let Some([min_x, min_y, max_x, max_y]) = rect_clamp {
                                    let lo_x = min_x + radius;
                                    let hi_x = (max_x - radius).max(lo_x);
                                    let lo_y = min_y + radius;
                                    let hi_y = (max_y - radius).max(lo_y);
                                    p.x = p.x.clamp(lo_x, hi_x);
                                    p.y = p.y.clamp(lo_y, hi_y);
                                }
                                p
                            },
                        );
                        total_torn += body.torn;
                    }
                }
            }
            if substeps == 0 {
                total_torn = body.torn;
            }
            let mut sensor_events: Vec<(i32, String, bool)> = Vec::new();
            if track_sensors {
                for s in &sensors {
                    sensor_keys.insert(s.name.clone(), s.key);
                }
                tracker.track(body, &sensors, |name, entered| {
                    let key = sensor_keys.get(name).copied().unwrap_or(0);
                    sensor_events.push((key, name.to_owned(), entered));
                });
            }
            write_deformable_step_snapshot(body, total_torn, &sensor_events, w);
        }
        DeformableCommand::SetParams {
            gravity_scale,
            category,
            mask,
        } => {
            body.gravity_scale = gravity_scale;
            body.category = category;
            body.mask = mask;
        }
        DeformableCommand::Rotate { rotation, pivot } => body.rotate(rotation, pivot),
        DeformableCommand::Wake => body.wake(),
        DeformableCommand::MoveBy(delta) => body.move_by(delta),
        DeformableCommand::Kick {
            velocity,
            replacing,
        } => body.kick(velocity, replacing),
        DeformableCommand::BeginGrab { point, reach } => {
            if let Some(offset) = body.begin_grab(point, reach) {
                w.bool(true);
                w.v3(offset);
            } else {
                w.bool(false);
            }
        }
        DeformableCommand::UpdateGrab(target) => body.update_grab(target),
        DeformableCommand::Raycast { from, to } => {
            if let Some((fraction, normal)) = body.raycast(from, to) {
                w.bool(true);
                w.f32(fraction);
                w.v3(normal);
            } else {
                w.bool(false);
            }
        }
        DeformableCommand::GetSnapshot => write_deformable_full_snapshot(body, w),
        DeformableCommand::Clone => {
            let cloned = DeformableSession {
                body: body.clone(),
                pinned: pinned.to_vec(),
                tracker: ParticleSensorTracker::new(),
                sensor_keys: HashMap::new(),
                last_out: Vec::new(),
            };
            let new_handle = deformables()
                .lock()
                .map(|mut t| t.insert(cloned))
                .unwrap_or(0);
            w.u64(new_handle);
        }
        DeformableCommand::StepBegin {
            gravity,
            per_particle_accel,
        } => {
            let active = body.step_begin(gravity, per_particle_accel.as_deref());
            w.bool(active);
            if active {
                w.u32(body.positions.len() as u32);
                for &p in &body.positions {
                    w.v3(p);
                }
                w.u32(body.previous.len() as u32);
                for &p in &body.previous {
                    w.v3(p);
                }
            }
        }
        DeformableCommand::StepIter {
            iteration,
            mut pressure_lambda,
            apply_projected,
        } => {
            if let Some(pts) = apply_projected {
                body.apply_projected(&pts);
            }
            body.step_constraint_iter(iteration as usize, &mut pressure_lambda);
            w.f32(pressure_lambda);
            w.u32(body.positions.len() as u32);
            for &p in &body.positions {
                w.v3(p);
            }
        }
        DeformableCommand::StepFinish { apply_projected } => {
            if let Some(pts) = apply_projected {
                body.apply_projected(&pts);
            }
            body.step_finish();
            write_deformable_step_snapshot(body, body.torn, &[], w);
        }
        DeformableCommand::GetVelocities => {
            let vels = body.velocities();
            w.u32(vels.len() as u32);
            for &v in vels {
                w.v3(v);
            }
        }
    }
}

fn particle_kind_u8(kind: ParticleKind) -> u8 {
    match kind {
        ParticleKind::Soft => 0,
        ParticleKind::Rope => 1,
        ParticleKind::Chain => 2,
        ParticleKind::Cloth => 3,
        ParticleKind::Fluid => 4,
        ParticleKind::Particles => 5,
    }
}

fn write_deformable_full_snapshot(body: &ParticleBody, w: &mut Writer<'_>) {
    w.u8(particle_kind_u8(body.kind));
    let flags = u8::from(body.is_3d) | (u8::from(body.sleeping) << 1);
    w.u8(flags);
    w.f32(body.radius);
    w.f32(body.rest_measure);
    w.f32(body.measure());
    w.u32(body.torn as u32);
    w.f32(body.gravity_scale);
    w.u32(body.category);
    w.u32(body.mask);
    w.v3(body.center());
    let (lower, upper) = body.bounds();
    w.v3(lower);
    w.v3(upper);
    w.u32(body.positions.len() as u32);
    for &p in &body.positions {
        w.v3(p);
    }
    w.u32(body.previous.len() as u32);
    for &p in &body.previous {
        w.v3(p);
    }
    w.u32(body.edges.len() as u32);
    for e in &body.edges {
        w.u32(e.a as u32);
        w.u32(e.b as u32);
        w.f32(e.length);
        w.bool(e.intact);
    }
    w.u32(body.triangles.len() as u32);
    for t in &body.triangles {
        w.u32(t[0] as u32);
        w.u32(t[1] as u32);
        w.u32(t[2] as u32);
    }
    let active = body.active_triangles();
    w.u32(active.len() as u32);
    for t in &active {
        w.u32(t[0] as u32);
        w.u32(t[1] as u32);
        w.u32(t[2] as u32);
    }
}

fn write_deformable_step_snapshot(
    body: &ParticleBody,
    torn: usize,
    sensor_events: &[(i32, String, bool)],
    w: &mut Writer<'_>,
) {
    let flags = u8::from(body.is_3d) | (u8::from(body.sleeping) << 1);
    w.u8(flags);
    w.u32(torn as u32);
    w.f32(body.measure());
    w.v3(body.center());
    let (lower, upper) = body.bounds();
    w.v3(lower);
    w.v3(upper);
    w.points(&body.positions);
    w.points(&body.previous);
    let edge_count = body.edges.len();
    let byte_len = edge_count.div_ceil(8);
    w.u32(edge_count as u32);
    w.u32(byte_len as u32);
    for chunk in body.edges.chunks(8) {
        let mut bits: u8 = 0;
        for (bit, edge) in chunk.iter().enumerate() {
            bits |= u8::from(edge.intact) << bit;
        }
        w.u8(bits);
    }
    let torn_cloth = (body.kind == ParticleKind::Cloth).then(|| body.active_triangles());
    let active = torn_cloth.as_deref().unwrap_or(&body.triangles);
    w.u32(active.len() as u32);
    for t in active {
        w.u32(t[0] as u32);
        w.u32(t[1] as u32);
        w.u32(t[2] as u32);
    }
    w.u32(sensor_events.len() as u32);
    for (key, name, entered) in sensor_events {
        w.i32(*key);
        w.str(name);
        w.bool(*entered);
    }
}

fn query_shape_proxy(shape: QueryShape) -> Proxy<'static> {
    match shape {
        QueryShape::Sphere { radius } => Proxy::point(V3::ZERO, radius.max(0.0)),
        QueryShape::Capsule {
            half_height,
            radius,
        } => Proxy::segment(
            V3::new(0.0, half_height, 0.0),
            V3::new(0.0, -half_height, 0.0),
            radius.max(0.0),
        ),
        QueryShape::Box { half_extents } => Proxy::from_box(half_extents),
    }
}

pub fn stateless_exec(input: &[u8]) -> Result<Vec<u8>, i32> {
    let mut r = Reader::new(input);
    let op = r.u8()?;
    let mut out = Vec::new();
    let mut w = Writer::new(&mut out);
    match op {
        STATELESS_OP_COLLIDER_PROJECT => {
            let collider = r.particle_collider()?;
            let point = r.v3()?;
            let previous = r.v3()?;
            let radius = r.f32()?;
            r.finish()?;
            w.v3(collider.project(point, previous, radius));
        }
        STATELESS_OP_OBSTACLES_PROJECT => {
            let obs_count = r.count(53)?;
            let mut colliders = Vec::with_capacity(obs_count);
            for _ in 0..obs_count {
                colliders.push(r.particle_collider()?);
            }
            let radius = r.f32()?;
            let pt_count = r.count(24)?;
            let mut points = Vec::with_capacity(pt_count);
            for _ in 0..pt_count {
                points.push((r.v3()?, r.v3()?));
            }
            r.finish()?;
            let obs = ParticleObstacles::new(&colliders, radius);
            w.u32(points.len() as u32);
            for (pt, prev) in points {
                w.v3(obs.project(pt, prev));
            }
        }
        STATELESS_OP_SURFACE_CREATE => {
            let src = r.surface_source()?;
            r.finish()?;
            if let Some(surface) = resolve_surface(&src, None) {
                w.bool(true);
                w.v3(surface.lower);
                w.v3(surface.upper);
                w.u32(surface.category);
                w.u32(surface.mask);
            } else {
                w.bool(false);
            }
        }
        STATELESS_OP_SURFACE_PROJECT => {
            let src = r.surface_source()?;
            let radius = r.f32()?;
            let pt_count = r.count(12)?;
            let mut points = Vec::with_capacity(pt_count);
            for _ in 0..pt_count {
                points.push(r.v3()?);
            }
            r.finish()?;
            if let Some(surface) = resolve_surface(&src, None) {
                w.bool(true);
                w.u32(points.len() as u32);
                for pt in points {
                    w.v3(surface.project(pt, radius));
                }
            } else {
                w.bool(false);
            }
        }
        STATELESS_OP_SURFACES_PROJECT => {
            let surf_count = r.count(1)?;
            let mut surfaces = Vec::with_capacity(surf_count.min(4096));
            for _ in 0..surf_count {
                let src = r.surface_source()?;
                if let Some(s) = resolve_surface(&src, None) {
                    surfaces.push(s);
                }
            }
            let radius = r.f32()?;
            let pt_count = r.count(12)?;
            let mut points = Vec::with_capacity(pt_count);
            for _ in 0..pt_count {
                points.push(r.v3()?);
            }
            r.finish()?;
            let collection = ParticleSurfaces::new(surfaces, radius);
            w.u32(points.len() as u32);
            for pt in points {
                w.v3(collection.project(pt));
            }
        }
        STATELESS_OP_REACH_IS_PASSED => {
            let collider = r.particle_collider()?;
            let radius = r.f32()?;
            let now = r.f4()?;
            let before = r.f4()?;
            let move_squared = r.f32()?;
            r.finish()?;
            let reach = ParticleReach::new(collider, radius);
            w.bool(reach.is_passed(now, before, move_squared));
            w.f4(reach.sphere.lower);
            w.f4(reach.sphere.upper);
            w.f4(reach.box_bounds.lower);
            w.f4(reach.box_bounds.upper);
            w.f32(reach.longest_move_squared);
        }
        STATELESS_OP_HEIGHT_SAMPLES_PATCH_RANGES => {
            let columns = r.u32()? as usize;
            let rows = r.u32()? as usize;
            let step = r.f32()?;
            let hn = r.count(4)?;
            let mut heights = Vec::with_capacity(hn);
            for _ in 0..hn {
                heights.push(r.f32()?);
            }
            r.finish()?;
            let samples = HeightSamples::new(heights, columns, rows, step);
            let ranges = samples.patch_height_ranges();
            w.u32(ranges.len() as u32);
            for range in ranges {
                w.f32(range[0]);
                w.f32(range[1]);
            }
        }
        STATELESS_OP_HULL_BUILD => {
            let n = r.count(12)?;
            let mut points = Vec::with_capacity(n);
            for _ in 0..n {
                points.push(r.v3()?);
            }
            r.finish()?;
            let valid = points.len() <= 256
                && points
                    .iter()
                    .all(|p| p.x.is_finite() && p.y.is_finite() && p.z.is_finite());
            if let Some(build) = valid.then(|| HullBuilder::hull(&points)).flatten() {
                w.bool(true);
                w.bool(build.is_closed());
                w.hull_build(&build);
            } else {
                w.bool(false);
            }
        }
        STATELESS_OP_DISTANCE_QUERY => {
            let a = r.query_shape()?;
            let xf_a = r.transform()?;
            let b = r.query_shape()?;
            let xf_b = r.transform()?;
            r.finish()?;
            let finite_xf = |xf: Transform| {
                xf.p.x.is_finite()
                    && xf.p.y.is_finite()
                    && xf.p.z.is_finite()
                    && xf.q.x.is_finite()
                    && xf.q.y.is_finite()
                    && xf.q.z.is_finite()
                    && xf.q.w.is_finite()
            };
            let finite_qs = |qs: QueryShape| match qs {
                QueryShape::Sphere { radius } => radius.is_finite() && radius >= 0.0,
                QueryShape::Box { half_extents } => {
                    half_extents.x.is_finite()
                        && half_extents.y.is_finite()
                        && half_extents.z.is_finite()
                        && half_extents.x >= 0.0
                        && half_extents.y >= 0.0
                        && half_extents.z >= 0.0
                }
                QueryShape::Capsule {
                    half_height,
                    radius,
                } => {
                    half_height.is_finite()
                        && radius.is_finite()
                        && half_height >= 0.0
                        && radius >= 0.0
                }
            };
            if !finite_xf(xf_a) || !finite_xf(xf_b) || !finite_qs(a) || !finite_qs(b) {
                return Err(LOOM_PHYSICS_ERR_PROTOCOL);
            }
            let pa = query_shape_proxy(a);
            let pb = query_shape_proxy(b);
            let out_d = p3_distance_default(&pa, &pb, xf_a.inv_mul(xf_b));
            w.bool(out_d.overlap);
            w.f32(out_d.distance);
            w.v3(out_d.point_a);
            w.v3(out_d.point_b);
            w.v3(out_d.normal);
            w.u32(out_d.iterations as u32);
        }
        STATELESS_OP_SOFT_STEP_GAS_COMPLIANCE => {
            let current = r.f32()?;
            let rest = r.f32()?;
            let floor = r.f32()?;
            let compressibility = r.f32()?;
            r.finish()?;
            w.f32(SoftStep::gas_compliance(
                current,
                rest,
                floor,
                compressibility,
            ));
        }
        STATELESS_OP_HULL_BOX => {
            let h = r.v3()?;
            r.finish()?;
            if !finite_v3(h) {
                return Err(LOOM_PHYSICS_ERR_PROTOCOL);
            }
            let build = HullBuilder::from_box(h);
            w.hull_build(&build);
        }
        STATELESS_OP_HULL_MASS => {
            let vc = r.count(12)?;
            let mut verts = Vec::with_capacity(vc);
            for _ in 0..vc {
                verts.push(r.v3()?);
            }
            let fc = r.count(8)?;
            let mut faces = Vec::with_capacity(fc);
            for _ in 0..fc {
                faces.push(Face {
                    first: r.i32()?,
                    count: r.i32()?,
                });
            }
            let fvc = r.count(4)?;
            let mut face_verts = Vec::with_capacity(fvc);
            for _ in 0..fvc {
                face_verts.push(r.i32()?);
            }
            let density = r.f32()?;
            r.finish()?;
            if verts.is_empty() || faces.is_empty() {
                w.mass_data(MassData::default());
            } else {
                let valid = density.is_finite()
                    && verts.iter().all(|&v| finite_v3(v))
                    && face_verts
                        .iter()
                        .all(|&fv| fv >= 0 && (fv as usize) < verts.len())
                    && faces.iter().all(|f| {
                        f.first >= 0
                            && f.count >= 3
                            && (f.first as usize)
                                .checked_add(f.count as usize)
                                .is_some_and(|end| end <= face_verts.len())
                    });
                if !valid {
                    return Err(LOOM_PHYSICS_ERR_PROTOCOL);
                }
                let m = HullBuilder::mass(
                    &verts,
                    0..verts.len(),
                    &faces,
                    0..faces.len(),
                    &face_verts,
                    density,
                );
                w.mass_data(m);
            }
        }
        STATELESS_OP_HULL_WRAP_CHECK => {
            let n = r.count(12)?;
            let mut pts = Vec::with_capacity(n);
            for _ in 0..n {
                pts.push(r.v3()?);
            }
            let depth = r.f32()?;
            let tol = r.f32()?;
            r.finish()?;
            let ok = pts.len() >= 4
                && pts.len() <= MAX_POLY_VERTICES
                && depth.is_finite()
                && tol.is_finite()
                && pts.iter().all(|&p| finite_v3(p));
            if ok {
                let mut lanes = HullLanes::new();
                lanes.load(&pts);
                w.bool(HullWrap::new(&pts, &lanes, depth, tol).is_some());
            } else {
                w.bool(false);
            }
        }
        STATELESS_OP_HULL_LANES_OP => {
            let subop = r.u8()?;
            let n = r.count(12)?;
            if n == 0 || n > MAX_POLY_VERTICES {
                return Err(LOOM_PHYSICS_ERR_PROTOCOL);
            }
            let mut verts = Vec::with_capacity(n);
            for _ in 0..n {
                verts.push(r.v3()?);
            }
            if !verts.iter().all(|&v| finite_v3(v)) {
                return Err(LOOM_PHYSICS_ERR_PROTOCOL);
            }
            match subop {
                1 => {
                    let xf = r.transform()?;
                    let dir = r.v3()?;
                    r.finish()?;
                    if !finite_xf(xf) || !finite_v3(dir) {
                        return Err(LOOM_PHYSICS_ERR_PROTOCOL);
                    }
                    let mut lanes = HullLanes::new();
                    lanes.load(&verts);
                    let (lower, upper, near, far) = lanes.bounds(xf, dir);
                    w.v3(lower);
                    w.v3(upper);
                    w.f32(near);
                    w.f32(far);
                }
                2 => {
                    let normal = r.v3()?;
                    let height = r.f32()?;
                    r.finish()?;
                    if !finite_v3(normal) || !height.is_finite() {
                        return Err(LOOM_PHYSICS_ERR_PROTOCOL);
                    }
                    let mut lanes = HullLanes::new();
                    lanes.load(&verts);
                    w.v3(lanes.corner(normal, height));
                }
                3 => {
                    let normal = r.v3()?;
                    let offset = r.f32()?;
                    let tol = r.f32()?;
                    r.finish()?;
                    if !finite_v3(normal) || !offset.is_finite() || !tol.is_finite() {
                        return Err(LOOM_PHYSICS_ERR_PROTOCOL);
                    }
                    let mut lanes = HullLanes::new();
                    lanes.load(&verts);
                    let (above, below) = lanes.sides(normal, offset, tol);
                    w.bool(above);
                    w.bool(below);
                }
                4 => {
                    let normal = r.v3()?;
                    r.finish()?;
                    if !finite_v3(normal) {
                        return Err(LOOM_PHYSICS_ERR_PROTOCOL);
                    }
                    let mut lanes = HullLanes::new();
                    lanes.load(&verts);
                    w.f32(lanes.lowest(normal));
                }
                5 => {
                    let normal = r.v3()?;
                    r.finish()?;
                    if !finite_v3(normal) {
                        return Err(LOOM_PHYSICS_ERR_PROTOCOL);
                    }
                    let mut lanes = HullLanes::new();
                    lanes.load(&verts);
                    let (low, high) = lanes.interval(normal);
                    w.f32(low);
                    w.f32(high);
                }
                6 => {
                    let xf = r.transform()?;
                    let normal = r.v3()?;
                    r.finish()?;
                    if !finite_xf(xf) || !finite_v3(normal) {
                        return Err(LOOM_PHYSICS_ERR_PROTOCOL);
                    }
                    w.f32(HullLanes::lowest_verts_transformed(&verts, xf, normal));
                }
                7 => {
                    let xf = r.transform()?;
                    r.finish()?;
                    if !finite_xf(xf) {
                        return Err(LOOM_PHYSICS_ERR_PROTOCOL);
                    }
                    let mut lanes = HullLanes::new();
                    let mut transformed = vec![V3::ZERO; verts.len()];
                    lanes.load_transformed(&verts, xf, &mut transformed);
                    w.u32(transformed.len() as u32);
                    for &v in &transformed {
                        w.v3(v);
                    }
                }
                8 => {
                    let normal = r.v3()?;
                    r.finish()?;
                    if !finite_v3(normal) {
                        return Err(LOOM_PHYSICS_ERR_PROTOCOL);
                    }
                    w.f32(HullLanes::lowest_verts(&verts, normal));
                }
                _ => return Err(LOOM_PHYSICS_ERR_PROTOCOL),
            }
        }
        STATELESS_OP_TERRAIN_MANIFOLD_BATCH => {
            let n = r.count(21)?;
            let mut items = Vec::with_capacity(n);
            for _ in 0..n {
                let m = r.local_manifold()?;
                let key = r.u32()?;
                let round = r.bool()?;
                items.push((m, key, round));
            }
            r.finish()?;
            let mut terrain = TerrainManifold::new();
            let mut points = vec![ClipVertex::default(); 32];
            for (m, key, round) in &items {
                terrain.add(m, *key, *round, &mut points);
            }
            w.f32(terrain.deepest);
            w.u32(terrain.count as u32);
            for pt in points.iter().take(terrain.count) {
                w.v3(pt.p);
                w.u32(pt.key);
                w.f32(pt.sep);
            }
        }
        STATELESS_OP_HEIGHTFIELD_PATCH_OP => {
            let hn = r.count(4)?;
            let mut heights = Vec::with_capacity(hn);
            for _ in 0..hn {
                heights.push(r.f32()?);
            }
            let cols = r.u32()? as usize;
            let rows = r.u32()? as usize;
            let step = r.f32()?;
            let x0 = r.u32()? as usize;
            let x1 = r.u32()? as usize;
            let z0 = r.u32()? as usize;
            let z1 = r.u32()? as usize;
            let cell = r.v3()?;
            let refit_range = if r.bool()? {
                Some([r.f32()?, r.f32()?])
            } else {
                None
            };
            let visit_args = if r.bool()? {
                Some((r.aabb()?, r.v3()?))
            } else {
                None
            };
            r.finish()?;
            let samples = HeightSamples::new(heights, cols, rows, step);
            if samples.columns < 2
                || samples.rows < 2
                || x0 >= x1
                || x1 >= samples.columns
                || z0 >= z1
                || z1 >= samples.rows
                || !finite_v3(cell)
                || cell.x == 0.0
                || cell.z == 0.0
            {
                return Err(LOOM_PHYSICS_ERR_PROTOCOL);
            }
            if let Some(rr) = refit_range {
                if !rr[0].is_finite() || !rr[1].is_finite() {
                    return Err(LOOM_PHYSICS_ERR_PROTOCOL);
                }
            }
            if let Some((box_aabb, tr)) = visit_args {
                if !finite_v3(box_aabb.lower) || !finite_v3(box_aabb.upper) || !finite_v3(tr) {
                    return Err(LOOM_PHYSICS_ERR_PROTOCOL);
                }
            }
            let mut patch = HeightfieldPatch::new(x0..x1, z0..z1, cell);
            patch.refit(&samples, refit_range);
            w.aabb(patch.bounds);
            if let Some((box_aabb, translation)) = visit_args {
                let mut tris: Vec<(V3, V3, V3, u32)> = Vec::new();
                patch.visit(&samples, box_aabb, translation, |a, b, c, key| {
                    tris.push((a, b, c, key));
                });
                w.u32(tris.len() as u32);
                for (a, b, c, key) in tris {
                    w.v3(a);
                    w.v3(b);
                    w.v3(c);
                    w.u32(key);
                }
            }
        }
        STATELESS_OP_MASS_OP => {
            match r.u8()? {
                1 => {
                    let h = r.v3()?;
                    let density = r.f32()?;
                    r.finish()?;
                    if !finite_v3(h) || !density.is_finite() {
                        return Err(LOOM_PHYSICS_ERR_PROTOCOL);
                    }
                    w.mass_data(Mass::from_box(h, density));
                }
                2 => {
                    let inertia = r.m3()?;
                    let mass = r.f32()?;
                    let offset = r.v3()?;
                    r.finish()?;
                    if !finite_v3(inertia.cols[0])
                        || !finite_v3(inertia.cols[1])
                        || !finite_v3(inertia.cols[2])
                        || !mass.is_finite()
                        || !finite_v3(offset)
                    {
                        return Err(LOOM_PHYSICS_ERR_PROTOCOL);
                    }
                    w.m3(Mass::shift(inertia, mass, offset));
                }
                _ => return Err(LOOM_PHYSICS_ERR_PROTOCOL),
            }
        }
        STATELESS_OP_TREE_PATH_BATCH => {
            exec_tree_op(&mut r, &mut w)?;
        }
        STATELESS_OP_PROXY_DISTANCE => {
            let a = r.proxy_spec()?;
            let b = r.proxy_spec()?;
            let xf = r.transform()?;
            r.finish()?;
            if !a.is_valid() || !b.is_valid() || !finite_xf(xf) {
                return Err(LOOM_PHYSICS_ERR_PROTOCOL);
            }
            let pa = a.as_proxy();
            let pb = b.as_proxy();
            let out_d = p3_distance_default(&pa, &pb, xf);
            w.bool(out_d.overlap);
            w.f32(out_d.distance);
            w.v3(out_d.point_a);
            w.v3(out_d.point_b);
            w.v3(out_d.normal);
            w.u32(out_d.iterations as u32);
        }
        _ => return Err(LOOM_PHYSICS_ERR_PROTOCOL),
    }
    Ok(out)
}

fn is_live_tree_leaf(tree: &BoxTree, leaf: i32) -> bool {
    leaf >= 0
        && (leaf as usize) < tree.nodes.len()
        && tree.nodes[leaf as usize].is_leaf()
        && tree.nodes[leaf as usize].height == 0
}

fn exec_tree_op(r: &mut Reader<'_>, w: &mut Writer<'_>) -> Result<(), i32> {
    let subop = r.u8()?;
    match subop {
        0 => {
            let n = r.count(28)?;
            let mut boxes = Vec::with_capacity(n);
            for _ in 0..n {
                let bounds = r.aabb()?;
                let data = r.i32()?;
                if !finite_v3(bounds.lower) || !finite_v3(bounds.upper) {
                    return Err(LOOM_PHYSICS_ERR_PROTOCOL);
                }
                boxes.push((bounds, data));
            }
            let from = r.v3()?;
            let to = r.v3()?;
            let extents = r.v3()?;
            let limit = r.f32()?;
            r.finish()?;
            if !finite_v3(from) || !finite_v3(to) || !finite_v3(extents) || !limit.is_finite() {
                return Err(LOOM_PHYSICS_ERR_PROTOCOL);
            }
            let mut tree = BoxTree::new();
            for (bounds, data) in boxes {
                let _ = tree.insert(bounds, data);
            }
            let path = TreePath::new(from, to, extents);
            let mut cursor = tree.root;
            let mut visited = Vec::new();
            while let Some(item) = tree.next_crossing(&mut cursor, &path, limit) {
                visited.push(item);
            }
            write_i32_vec(&visited, w);
            Ok(())
        }
        1 => {
            r.finish()?;
            let mut table = trees().lock().map_err(|_| LOOM_PHYSICS_ERR_PANIC)?;
            w.u64(table.insert(BoxTree::new()));
            Ok(())
        }
        2 => {
            let handle = r.u64()?;
            r.finish()?;
            let mut table = trees().lock().map_err(|_| LOOM_PHYSICS_ERR_PANIC)?;
            w.bool(table.remove(handle));
            Ok(())
        }
        3..=11 => {
            let handle = r.u64()?;
            let tree_arc = {
                let table = trees().lock().map_err(|_| LOOM_PHYSICS_ERR_PANIC)?;
                table.get(handle).ok_or(LOOM_PHYSICS_ERR_INVALID_HANDLE)?
            };
            let mut tree = tree_arc.lock().map_err(|_| LOOM_PHYSICS_ERR_PANIC)?;
            match subop {
                3 => {
                    let bounds = r.aabb()?;
                    let data = r.i32()?;
                    r.finish()?;
                    if !finite_v3(bounds.lower) || !finite_v3(bounds.upper) {
                        return Err(LOOM_PHYSICS_ERR_PROTOCOL);
                    }
                    let leaf = tree.insert(bounds, data);
                    w.i32(leaf);
                    w.i32(tree.root);
                }
                4 => {
                    let leaf = r.i32()?;
                    r.finish()?;
                    if !is_live_tree_leaf(&tree, leaf) {
                        return Err(LOOM_PHYSICS_ERR_PROTOCOL);
                    }
                    tree.remove(leaf);
                    w.i32(tree.root);
                }
                5 => {
                    let leaf = r.i32()?;
                    let bounds = r.aabb()?;
                    r.finish()?;
                    if !is_live_tree_leaf(&tree, leaf)
                        || !finite_v3(bounds.lower)
                        || !finite_v3(bounds.upper)
                    {
                        return Err(LOOM_PHYSICS_ERR_PROTOCOL);
                    }
                    tree.move_leaf(leaf, bounds);
                    w.i32(tree.root);
                }
                6 => {
                    let leaf = r.i32()?;
                    let bounds = r.aabb()?;
                    r.finish()?;
                    if !is_live_tree_leaf(&tree, leaf)
                        || !finite_v3(bounds.lower)
                        || !finite_v3(bounds.upper)
                    {
                        return Err(LOOM_PHYSICS_ERR_PROTOCOL);
                    }
                    tree.enlarge(leaf, bounds);
                    w.i32(tree.root);
                }
                7 => {
                    r.finish()?;
                    tree.rebuild();
                    w.i32(tree.root);
                }
                8 => {
                    r.finish()?;
                    w.i32(tree.root);
                }
                9 => {
                    let bounds = r.aabb()?;
                    r.finish()?;
                    if !finite_v3(bounds.lower) || !finite_v3(bounds.upper) {
                        return Err(LOOM_PHYSICS_ERR_PROTOCOL);
                    }
                    let mut visited = Vec::new();
                    tree.visit(bounds, |item| visited.push(item));
                    write_i32_vec(&visited, w);
                }
                10 => {
                    let mut cursor = r.i32()?;
                    let from = r.v3()?;
                    let to = r.v3()?;
                    let extents = r.v3()?;
                    let limit = r.f32()?;
                    r.finish()?;
                    if !(cursor == -1
                        || (cursor >= 0
                            && (cursor as usize) < tree.nodes.len()
                            && tree.nodes[cursor as usize].height >= 0))
                        || !finite_v3(from)
                        || !finite_v3(to)
                        || !finite_v3(extents)
                        || !limit.is_finite()
                    {
                        return Err(LOOM_PHYSICS_ERR_PROTOCOL);
                    }
                    let path = TreePath::new(from, to, extents);
                    let item = tree.next_crossing(&mut cursor, &path, limit);
                    w.i32(cursor);
                    if let Some(d) = item {
                        w.bool(true);
                        w.i32(d);
                    } else {
                        w.bool(false);
                    }
                }
                11 => {
                    let from = r.v3()?;
                    let to = r.v3()?;
                    let extents = r.v3()?;
                    let limit = r.f32()?;
                    r.finish()?;
                    if !finite_v3(from)
                        || !finite_v3(to)
                        || !finite_v3(extents)
                        || !limit.is_finite()
                    {
                        return Err(LOOM_PHYSICS_ERR_PROTOCOL);
                    }
                    let path = TreePath::new(from, to, extents);
                    let mut cursor = tree.root;
                    let mut visited = Vec::new();
                    while let Some(item) = tree.next_crossing(&mut cursor, &path, limit) {
                        visited.push(item);
                    }
                    write_i32_vec(&visited, w);
                }
                _ => return Err(LOOM_PHYSICS_ERR_PROTOCOL),
            }
            Ok(())
        }
        _ => Err(LOOM_PHYSICS_ERR_PROTOCOL),
    }
}
