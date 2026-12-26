use super::{Input, Output};
use loom_physics_2d::body_islands::{BodyIslands, IslandWorld};
use loom_physics_2d::box_tree::BoxTree;
use loom_physics_2d::contact_coloring::{ContactColoring, OVERFLOW};
use loom_physics_2d::math::Aabb;
use loom_physics_2d::pair_map::{PairMap, pair_key};
use loom_physics_2d::physics_buffer::PhysicsBuffer;
use loom_physics_2d::physics_world::{IslandSim, IslandState, PhysicsContact, PhysicsJoint, body_flags};

fn bounds(input: &mut Input) -> Aabb {
    Aabb { lower: input.v2(), upper: input.v2() }
}

fn tree(input: &mut Input, out: &mut Output) {
    let n = input.u32() as usize;
    let rounds = input.u32();
    if n > input.words.len() / 4 || rounds as usize > input.words.len() / 25 {
        input.failed = true;
        return;
    }
    let mut tree = BoxTree::default();
    let mut ids = Vec::new();
    let mut hits = PhysicsBuffer::default();
    for i in 0..n {
        let proxy = tree.insert(bounds(input), i as i32);
        ids.push(proxy);
        out.i32(proxy);
    }
    for _ in 0..rounds {
        let moving = input.u32() as usize;
        tree.move_leaf(ids.get(moving).copied().unwrap_or(-1), bounds(input));
        let enlarging = input.u32() as usize;
        tree.enlarge(ids.get(enlarging).copied().unwrap_or(-1), bounds(input));
        tree.rebuild();
        let replacing = input.u32() as usize;
        let Some(id) = ids.get_mut(replacing) else {
            input.failed = true;
            return;
        };
        tree.remove(*id);
        *id = tree.insert(bounds(input), replacing as i32);
        out.i32(*id);
        out.i32(tree.root());
        out.u32(tree.leaf_count() as u32);
        hits.clear();
        tree.query(bounds(input), &mut hits);
        for i in 0..n {
            out.i32(hits.get(i as i32).copied().unwrap_or(-1));
        }
        let from = input.v2();
        let to = input.v2();
        let limit = input.f32();
        let mode = input.u32();
        let mut count = 0;
        tree.ray_cast(from, to, limit, |id, fraction| {
            count += 1;
            out.i32(id);
            out.f32(fraction);
            match mode {
                0 => -1.0,
                1 => 0.0,
                2 => fraction * 0.5,
                3 => 0.5,
                _ => f32::NAN,
            }
        });
        for _ in count..n {
            out.i32(-1);
            out.f32(0.0);
        }
    }
    for node in tree.nodes() {
        out.v2(node.bounds.lower);
        out.v2(node.bounds.upper);
        out.i32(node.parent);
        out.i32(node.child1);
        out.i32(node.child2);
        out.i32(node.height);
        out.i32(node.data);
        out.bool(node.enlarged);
    }
}

fn map(input: &mut Input, out: &mut Output) {
    let mut pairs = PairMap::with_capacity(input.u32() as usize);
    let count = input.u32();
    let operations = input.u32();
    if count as usize > input.words.len() / 2 || operations as usize > input.words.len() / 3 {
        input.failed = true;
        return;
    }
    let mut keys = Vec::new();
    for _ in 0..count {
        let a = input.i32();
        let b = input.i32();
        let key = if a < 0 { u64::MAX } else { pair_key(a, b) };
        keys.push(key);
        out.u32((key >> 32) as u32);
        out.u32(key as u32);
    }
    for _ in 0..operations {
        let op = input.u32();
        let Some(&key) = keys.get(input.u32() as usize) else {
            input.failed = true;
            return;
        };
        let value = input.i32();
        out.i32(pairs.find(key));
        match op {
            0 => pairs.insert(key, value),
            1 => pairs.update(key, value),
            _ => pairs.remove(key),
        }
        out.i32(pairs.find(key));
        out.u32(pairs.bytes() as u32);
    }
    for key in keys {
        out.i32(pairs.find(key));
    }
}

fn buffer(input: &mut Input, out: &mut Output) {
    let capacity = input.u32() as usize;
    let operations = input.u32();
    if capacity > 1 << 20 || operations as usize > input.words.len() / 3 {
        input.failed = true;
        return;
    }
    let mut items = PhysicsBuffer::with_capacity(capacity);
    for _ in 0..operations {
        let op = input.u32();
        let n = input.u32() as usize;
        let value = input.i32();
        if n > 1 << 20 {
            input.failed = true;
            return;
        }
        let mut popped = -1;
        match op {
            0 => items.push(value),
            1 => {
                items.resize(n, value);
            }
            2 => {
                items.reserve(n);
            }
            3 => popped = items.pop().unwrap_or(-1),
            4 => {
                if !items.is_empty() {
                    items.swap_remove(n % items.len());
                }
            }
            5 => items.list(n, |i| i as i32 & value == 0),
            6 => items.clear(),
            _ => {
                items.pop();
            }
        }
        out.u32(items.len() as u32);
        out.u32(items.bytes() as u32);
        out.i32(popped);
        out.i32(if items.is_empty() { -1 } else { items.as_slice()[n % items.len()] });
        out.i32(items.as_slice().last().copied().unwrap_or(-1));
    }
}

struct State {
    flags: u32,
    moving: bool,
}

impl IslandState for State {
    fn flags(&self) -> u32 {
        self.flags
    }

    fn set_flags(&mut self, flags: u32) {
        self.flags = flags;
    }

    fn is_moving(&self) -> bool {
        self.moving
    }

    fn stop(&mut self) {
        self.flags &= !body_flags::AWAKE;
        self.moving = false;
    }
}

struct Sim(f32);

impl IslandSim for Sim {
    fn sleep_time(&self) -> f32 {
        self.0
    }

    fn set_sleep_time(&mut self, time: f32) {
        self.0 = time;
    }
}

struct Contact {
    bodies: (i32, i32),
    flags: u8,
    points: usize,
    color: u8,
}

impl PhysicsContact for Contact {
    fn bodies(&self) -> (i32, i32) {
        self.bodies
    }

    fn flags(&self) -> u8 {
        self.flags
    }

    fn color(&self) -> u8 {
        self.color
    }

    fn set_color(&mut self, color: u8) {
        self.color = color;
    }
}

struct Joint {
    bodies: (i32, i32),
    alive: bool,
    driven: bool,
}

impl PhysicsJoint for Joint {
    fn alive(&self) -> bool {
        self.alive
    }
}

fn write_list(items: &PhysicsBuffer<i32>, out: &mut Output) {
    out.u32(items.len() as u32);
    for &item in items.as_slice() {
        out.i32(item);
    }
}

fn islands(input: &mut Input, out: &mut Output) {
    let n = input.u32() as usize;
    let nc = input.u32() as usize;
    let nj = input.u32() as usize;
    let threshold = input.f32();
    if n > input.words.len() / 3 || nc > input.words.len() / 4 || nj > input.words.len() / 4 {
        input.failed = true;
        return;
    }
    let mut states = Vec::new();
    let mut sims = Vec::new();
    let mut contacts = Vec::new();
    let mut joints = Vec::new();
    let mut awake = PhysicsBuffer::default();
    let mut solved = PhysicsBuffer::default();
    let mut active = PhysicsBuffer::default();
    for _ in 0..n {
        states.push(State { flags: input.u32(), moving: input.u32() != 0 });
        sims.push(Sim(input.f32()));
    }
    for _ in 0..nc {
        contacts.push(Contact {
            bodies: (input.i32(), input.i32()),
            flags: input.u32() as u8,
            points: input.u32() as usize,
            color: 255,
        });
    }
    for _ in 0..nj {
        let bodies = (input.i32(), input.i32());
        if bodies.0 as usize >= n || bodies.1 as usize >= n {
            input.failed = true;
            return;
        }
        joints.push(Joint { bodies, alive: input.u32() != 0, driven: input.u32() != 0 });
    }
    let mut coloring = ContactColoring::default();
    let mut islands = BodyIslands::default();
    for _ in 0..2 {
        awake.list(n, |i| states[i].flags & body_flags::AWAKE != 0);
        active.list(nj, |i| {
            let (a, b) = joints[i].bodies;
            joints[i].alive && (states[a as usize].flags | states[b as usize].flags) & body_flags::AWAKE != 0
        });
        let (bundles, points) = coloring.color(&mut contacts, &states, &mut solved, 11, |contact, color| {
            if color == OVERFLOW { 2 } else { contact.points }
        });
        out.u32(bundles as u32);
        out.u32(points as u32);
        for contact in &contacts {
            out.u32(contact.color.into());
        }
        write_list(&solved, out);
        for i in 0..bundles {
            let (point, count) = coloring.span(i);
            out.u32(point as u32);
            out.u32(count as u32);
            for lane in 0..4 {
                out.i32(coloring.slots()[i * 4 + lane]);
            }
        }
        let world = IslandWorld {
            awake: &mut awake,
            states: &mut states,
            sims: &mut sims,
            contacts: &contacts,
            solved_contacts: &mut solved,
            contact_mask: 3,
            joints: &joints,
            active_joints: &mut active,
        };
        let count = islands.sleep_world(
            world,
            threshold,
            |id, states, _| states[id as usize].stop(),
            |joint, _, sims| {
                if joint.driven {
                    sims[joint.bodies.1 as usize].0 = 0.0;
                }
                joint.bodies
            },
        );
        out.u32(count as u32);
        write_list(&awake, out);
        write_list(&solved, out);
        write_list(&active, out);
        for i in 0..n {
            out.i32(islands.parent(i as i32));
            out.u32(states[i].flags);
            out.bool(states[i].moving);
            out.f32(sims[i].0);
        }
    }
}

pub fn run(tag: u32, input: &mut Input, out: &mut Output) {
    match tag {
        10 => tree(input, out),
        11 => map(input, out),
        12 => buffer(input, out),
        _ => islands(input, out),
    }
}
