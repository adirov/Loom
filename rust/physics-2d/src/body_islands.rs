use crate::admission::{MAX_CONTACTS, MAX_GEOMETRY_ROWS, MAX_JOINTS};
use crate::blocks::Blocks;
use crate::math::min;
use crate::physics_buffer::PhysicsBuffer;
use crate::physics_world::body_flags::{ALIVE, AWAKE, DYNAMIC, KINEMATIC};
use crate::physics_world::contact_flags::TOUCHING;
use crate::physics_world::{IslandSim, IslandState, PhysicsContact, PhysicsJoint};

#[derive(Debug, Default)]
pub struct BodyIslands {
    parents: Vec<i32>,
    least: Vec<f32>,
}

pub struct IslandWorld<'a, State, Sim, Contact, Joint> {
    pub awake: &'a mut PhysicsBuffer<i32>,
    pub states: &'a mut [State],
    pub sims: &'a mut [Sim],
    pub contacts: &'a Blocks<Contact>,
    pub solved_contacts: &'a mut PhysicsBuffer<i32>,
    pub contact_mask: u8,
    pub joints: &'a [Joint],
    pub active_joints: &'a mut PhysicsBuffer<i32>,
}

impl BodyIslands {
    pub fn bytes(&self) -> usize {
        (self.parents.capacity() + self.least.capacity()) * 4
    }

    pub fn parent(&self, body: i32) -> i32 {
        self.parents.get(body as usize).copied().unwrap_or(-1)
    }

    pub fn set_parent(&mut self, body: i32, parent: i32) {
        if let Some(kept) = self.parents.get_mut(body as usize) {
            *kept = parent;
        }
    }

    fn reset(&mut self, bodies: &[i32], states: &[impl IslandState]) {
        if self.parents.len() < states.len() {
            self.parents.resize(states.len(), -1);
            self.least.resize(states.len(), f32::INFINITY);
        }
        for &id in bodies {
            let i = id as usize;
            let Some(state) = states.get(i) else { continue };
            self.parents[i] = if state.flags() & DYNAMIC != 0 { id } else { -1 };
            self.least[i] = f32::INFINITY;
        }
    }

    #[inline]
    pub fn root(&mut self, body: i32) -> i32 {
        let mut root = self.parent(body);
        if root == body {
            return body;
        }
        while root >= 0 && self.parents[root as usize] != root {
            root = self.parents[root as usize];
        }
        if root < 0 {
            return -1;
        }
        let mut i = body as usize;
        while self.parents[i] != root {
            let next = self.parents[i];
            self.parents[i] = root;
            i = next as usize;
        }
        root
    }

    #[inline]
    pub fn join(&mut self, a: i32, b: i32) {
        let first = self.root(a);
        let second = self.root(b);
        if first != second && first >= 0 && second >= 0 {
            self.parents[first.max(second) as usize] = first.min(second);
        }
    }

    #[inline]
    fn connect(
        &mut self,
        (a, b): (i32, i32),
        states: &[impl IslandState],
        sims: &mut [impl IslandSim],
        waking_allowed: bool,
    ) -> bool {
        let (ia, ib) = (a as usize, b as usize);
        let (Some(sa), Some(sb)) = (states.get(ia), states.get(ib)) else { return true };
        if ia >= sims.len() || ib >= sims.len() {
            return true;
        }
        let (fa, fb) = (sa.flags(), sb.flags());
        if fa & fb & DYNAMIC != 0 {
            if !waking_allowed && fa & fb & AWAKE == 0 {
                return false;
            }
            self.join(a, b);
        } else if fa & KINEMATIC != 0 && fb & DYNAMIC != 0 {
            if sa.is_moving() {
                sims[ib].set_sleep_time(0.0);
            }
        } else if fb & KINEMATIC != 0 && fa & DYNAMIC != 0 && sb.is_moving() {
            sims[ia].set_sleep_time(0.0);
        }
        true
    }

    fn join_world<S: IslandState, M: IslandSim, C: PhysicsContact, J: PhysicsJoint>(
        &mut self,
        world: &mut IslandWorld<'_, S, M, C, J>,
        waking_allowed: bool,
        joint: &mut impl FnMut(&J, &[S], &mut [M]) -> (i32, i32),
    ) -> bool {
        self.reset(world.awake.as_slice(), world.states);
        for &id in world.solved_contacts.as_slice() {
            let Some(contact) = world.contacts.get(id as usize) else { continue };
            if !self.connect(contact.bodies(), world.states, world.sims, waking_allowed) {
                return false;
            }
        }
        for &id in world.active_joints.as_slice() {
            let Some(j) = world.joints.get(id as usize) else { continue };
            let pair = joint(j, world.states, world.sims);
            if !self.connect(pair, world.states, world.sims, waking_allowed) {
                return false;
            }
        }
        for &id in world.awake.as_slice() {
            let i = id as usize;
            let (Some(state), Some(sim)) = (world.states.get(i), world.sims.get(i)) else { continue };
            if state.flags() & AWAKE != 0 && self.parent(id) >= 0 {
                let root = self.root(id);
                if root >= 0 {
                    let time = &mut self.least[root as usize];
                    *time = min(*time, sim.sleep_time());
                }
            }
        }
        true
    }

    fn sleep<S: IslandState, M: IslandSim>(
        &mut self,
        bodies: &[i32],
        states: &mut [S],
        sims: &mut [M],
        time_to_sleep: f32,
        mut platform: impl FnMut(i32, &mut [S], &mut [M]),
    ) -> usize {
        let mut awake_count = 0;
        for &id in bodies {
            let i = id as usize;
            let (Some(state), Some(sim)) = (states.get_mut(i), sims.get_mut(i)) else { continue };
            let flags = state.flags();
            if flags & KINEMATIC != 0 {
                if flags & AWAKE != 0 {
                    if sim.sleep_time() >= time_to_sleep {
                        platform(id, states, sims);
                    } else {
                        awake_count += 1;
                    }
                }
                continue;
            }
            let root = self.root(id);
            if root < 0 {
                continue;
            }
            let time = self.least[root as usize];
            if !(time < f32::INFINITY) {
                continue;
            }
            if time >= time_to_sleep {
                state.stop();
            } else {
                if flags & AWAKE == 0 {
                    state.set_flags(flags | AWAKE);
                    sim.set_sleep_time(0.0);
                }
                awake_count += 1;
            }
        }
        awake_count
    }

    pub fn sleep_world<S: IslandState, M: IslandSim, C: PhysicsContact, J: PhysicsJoint>(
        &mut self,
        mut world: IslandWorld<'_, S, M, C, J>,
        time_to_sleep: f32,
        platform: impl FnMut(i32, &mut [S], &mut [M]),
        mut joint: impl FnMut(&J, &[S], &mut [M]) -> (i32, i32),
    ) -> usize {
        if world.states.len() > MAX_GEOMETRY_ROWS
            || world.sims.len() > MAX_GEOMETRY_ROWS
            || world.contacts.len() > MAX_CONTACTS
            || world.joints.len() > MAX_JOINTS
        {
            return 0;
        }
        if !self.join_world(&mut world, false, &mut joint) {
            world.awake.list(world.sims.len().min(world.states.len()), |i| world.states[i].flags() & ALIVE != 0);
            world.solved_contacts.list(world.contacts.len(), |i| {
                world.contacts[i].flags() & world.contact_mask == TOUCHING
            });
            world.active_joints.list(world.joints.len(), |i| world.joints[i].alive());
            self.join_world(&mut world, true, &mut joint);
        }
        self.sleep(world.awake.as_slice(), world.states, world.sims, time_to_sleep, platform)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy)]
    struct State(u32);

    impl IslandState for State {
        fn flags(&self) -> u32 {
            self.0
        }

        fn set_flags(&mut self, flags: u32) {
            self.0 = flags;
        }

        fn is_moving(&self) -> bool {
            self.0 & AWAKE != 0
        }

        fn stop(&mut self) {
            self.0 &= !AWAKE;
        }
    }

    impl IslandSim for f32 {
        fn sleep_time(&self) -> f32 {
            *self
        }

        fn set_sleep_time(&mut self, time: f32) {
            *self = time;
        }
    }

    #[test]
    fn islands_share_their_lowest_body() {
        let mut islands = BodyIslands::default();
        islands.reset(&[0, 1, 2, 3, 4, 5], &[State(DYNAMIC); 6]);
        islands.join(4, 5);
        islands.join(2, 3);
        islands.join(3, 5);
        assert_eq!([0, 1, 2, 3, 4, 5].map(|body| islands.root(body)), [0, 1, 2, 2, 2, 2]);
        assert_eq!(islands.parent(5), 2);
    }

    #[test]
    fn lower_roots_and_path_compression() {
        let mut islands = BodyIslands::default();
        islands.reset(&[0, 1, 2, 3], &[State(DYNAMIC); 4]);
        islands.join(3, 2);
        islands.join(1, 2);
        islands.join(1, 0);
        islands.join(-1, 3);
        assert_eq!(islands.root(i32::MAX), -1);
        assert_eq!(islands.root(3), 0);
        assert_eq!(islands.parent(3), 0);
        assert_eq!(islands.parent(2), 0);
    }

    #[test]
    fn moving_platform_and_island_sleep() {
        let mut states = [State(DYNAMIC | AWAKE), State(DYNAMIC), State(KINEMATIC | AWAKE), State(DYNAMIC | AWAKE)];
        let mut times = [1.0f32; 4];
        let mut islands = BodyIslands::default();
        let bodies = [0, 1, 2, 3];
        islands.reset(&bodies, &states);
        assert!(!islands.connect((0, 1), &states, &mut times, false));
        assert!(islands.connect((0, 1), &states, &mut times, true));
        assert!(islands.connect((2, 0), &states, &mut times, true));
        assert_eq!(times[0], 0.0);
        islands.least[0] = times[0];
        islands.least[3] = times[3];
        let mut platform = -1;
        let count = islands.sleep(&bodies, &mut states, &mut times, 0.5, |i, _, _| platform = i);
        assert_eq!(platform, 2);
        assert_eq!(count, 2);
        assert_eq!(states[1].0, DYNAMIC | AWAKE);
        assert_eq!(times[1], 0.0);
        assert_eq!(states[3].0, DYNAMIC);
    }
}
