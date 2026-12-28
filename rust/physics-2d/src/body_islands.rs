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

enum Link {
    Together,
    Apart,
    Asleep,
}

#[inline]
fn link((a, b): (i32, i32), states: &[impl IslandState], sims: &mut [impl IslandSim]) -> Link {
    let (ia, ib) = (a as usize, b as usize);
    let (Some(sa), Some(sb)) = (states.get(ia), states.get(ib)) else { return Link::Apart };
    if ia >= sims.len() || ib >= sims.len() {
        return Link::Apart;
    }
    let (fa, fb) = (sa.flags(), sb.flags());
    if fa & fb & DYNAMIC != 0 {
        return if fa & fb & AWAKE != 0 { Link::Together } else { Link::Asleep };
    }
    if fa & KINEMATIC != 0 && fb & DYNAMIC != 0 {
        if sa.is_moving() {
            sims[ib].set_sleep_time(0.0);
        }
    } else if fb & KINEMATIC != 0 && fa & DYNAMIC != 0 && sb.is_moving() {
        sims[ia].set_sleep_time(0.0);
    }
    Link::Apart
}

impl<State, Sim, Contact, Joint> IslandWorld<'_, State, Sim, Contact, Joint>
where
    State: IslandState,
    Sim: IslandSim,
    Contact: PhysicsContact,
    Joint: PhysicsJoint,
{
    fn links(
        &mut self,
        joint: &mut impl FnMut(&Joint, &[State], &mut [Sim]) -> (i32, i32),
        mut each: impl FnMut((i32, i32), Link) -> bool,
    ) -> bool {
        self.solved_contacts.as_slice().iter().filter_map(|&id| self.contacts.get(id as usize)).all(|contact| {
            let pair = contact.bodies();
            each(pair, link(pair, self.states, self.sims))
        }) && self.active_joints.as_slice().iter().filter_map(|&id| self.joints.get(id as usize)).all(|j| {
            let pair = joint(j, self.states, self.sims);
            each(pair, link(pair, self.states, self.sims))
        })
    }

    pub(crate) fn count_if_all_stay_awake(
        &mut self,
        mut joint: impl FnMut(&Joint, &[State], &mut [Sim]) -> (i32, i32),
    ) -> Option<usize> {
        if !self.links(&mut joint, |_, link| !matches!(link, Link::Asleep)) {
            return None;
        }
        let moves = |&&id: &&i32| {
            let flags = self.states.get(id as usize).map_or(0, |state| state.flags());
            flags & AWAKE != 0 && flags & (DYNAMIC | KINEMATIC) != 0
        };
        Some(self.awake.as_slice().iter().filter(moves).count())
    }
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

    pub(crate) fn make_room(&mut self, bodies: usize) {
        if self.parents.len() < bodies {
            self.parents.resize(bodies, -1);
            self.least.resize(bodies, f32::INFINITY);
        }
    }

    fn reset(&mut self, bodies: &[i32], states: &[impl IslandState]) {
        self.make_room(states.len());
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
    fn connect(&mut self, (a, b): (i32, i32), link: Link, waking_allowed: bool) -> bool {
        match link {
            Link::Apart => true,
            Link::Asleep if !waking_allowed => false,
            Link::Asleep | Link::Together => {
                self.join(a, b);
                true
            }
        }
    }

    fn join_world<S: IslandState, M: IslandSim, C: PhysicsContact, J: PhysicsJoint>(
        &mut self,
        world: &mut IslandWorld<'_, S, M, C, J>,
        waking_allowed: bool,
        joint: &mut impl FnMut(&J, &[S], &mut [M]) -> (i32, i32),
    ) -> bool {
        self.reset(world.awake.as_slice(), world.states);
        if !world.links(joint, |pair, link| self.connect(pair, link, waking_allowed)) {
            return false;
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
    use crate::types::Contact;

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

    #[derive(Clone, Copy)]
    struct Rope(i32, i32);

    impl PhysicsJoint for Rope {
        fn alive(&self) -> bool {
            true
        }
    }

    #[test]
    fn a_step_in_which_nobody_can_sleep_needs_no_islands() {
        let mut seed = 7_u32;
        let mut random = |end: u32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) % end
        };
        let (mut short, mut long) = (0, 0);
        for _ in 0..500 {
            let states: Vec<_> = (0..12)
                .map(|_| {
                    let kind = [DYNAMIC, DYNAMIC, DYNAMIC, KINEMATIC, 0][random(5) as usize];
                    State(ALIVE | kind | if kind != 0 && random(16) != 0 { AWAKE } else { 0 })
                })
                .collect();
            let times: Vec<_> = (0..12).map(|_| random(40) as f32 * 0.01).collect();
            let mut pair = || (random(12) as i32, random(12) as i32);
            let contacts: Blocks<Contact> = (0..8)
                .map(|_| {
                    let (body_a, body_b) = pair();
                    Contact { body_a, body_b, flags: TOUCHING, ..Contact::default() }
                })
                .collect();
            let joints = [pair(), pair()].map(|(a, b)| Rope(a, b));
            let run = |search: bool| {
                let (mut states, mut times) = (states.clone(), times.clone());
                let [mut awake, mut solved, mut active] = [(); 3].map(|()| PhysicsBuffer::default());
                awake.list(12, |i| states[i].0 & AWAKE != 0);
                solved.list(8, |_| true);
                active.list(2, |_| true);
                let mut world = IslandWorld {
                    awake: &mut awake,
                    states: &mut states[..],
                    sims: &mut times[..],
                    contacts: &contacts,
                    solved_contacts: &mut solved,
                    contact_mask: TOUCHING,
                    joints: &joints,
                    active_joints: &mut active,
                };
                let ends = |rope: &Rope, _: &[State], _: &mut [f32]| (rope.0, rope.1);
                let count = if search {
                    Some(BodyIslands::default().sleep_world(world, 0.5, |_, _, _| panic!("Nobody rested so long"), ends))
                } else {
                    world.count_if_all_stay_awake(ends)
                };
                count.map(|count| (count, states.iter().map(|state| state.0).collect::<Vec<_>>(), times))
            };
            match run(false) {
                Some(quick) => {
                    assert_eq!(Some(quick), run(true));
                    short += 1;
                }
                None => {
                    assert!(states.iter().any(|state| state.0 & (AWAKE | DYNAMIC) == DYNAMIC));
                    long += 1;
                }
            }
        }
        assert!(short > 50 && long > 50, "{short} {long}");
    }

    #[test]
    fn moving_platform_and_island_sleep() {
        let mut states = [State(DYNAMIC | AWAKE), State(DYNAMIC), State(KINEMATIC | AWAKE), State(DYNAMIC | AWAKE)];
        let mut times = [1.0f32; 4];
        let mut islands = BodyIslands::default();
        let bodies = [0, 1, 2, 3];
        islands.reset(&bodies, &states);
        assert!(!islands.connect((0, 1), link((0, 1), &states, &mut times), false));
        assert!(islands.connect((0, 1), link((0, 1), &states, &mut times), true));
        assert!(islands.connect((2, 0), link((2, 0), &states, &mut times), true));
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
