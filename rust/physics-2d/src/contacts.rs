use std::array::from_fn;
use std::mem::{replace, take};

use crate::admission::MAX_CONTACTS;
use crate::blocks::BLOCK;
use crate::boxes::{BoxPair, collide_boxes, is_box};
use crate::collision::{LINEAR_SLOP, collide_or_gap, has_gap};
use crate::distance::distance;
use crate::lanes::LANES;
use crate::math::{Transform, cross_sv, dot, inv_mul_transforms, max, min};
use crate::pair_map::pair_key;
use crate::physics_buffer::empty;
use crate::physics_world::body_flags::AWAKE;
use crate::physics_world::contact_flags::{EVENTS, LEFT_OUT, SENSOR, TOUCHING};
use crate::support::{ContactView, collide_result};
use crate::touches::{Contacts, Found, Touch, add_touch, drop_touch};
use crate::types::{Contact, ContactEvent, shape_flags};
use crate::world::{Bodies, StaticContact, World};

impl Bodies<'_> {
    fn sensor_overlap(&self, c: &Contact, xf_a: Transform, xf_b: Transform) -> bool {
        let (a, b) = (self.polygon(c.shape_a), self.polygon(c.shape_b));
        distance(&a.v.transformed(xf_a), a.count, &b.v.transformed(xf_b), b.count).2 <= a.radius + b.radius
    }

    fn passes_one_way(&self, c: &Contact, first: bool) -> bool {
        let (platform, other) = if first { (c.shape_a, c.shape_b) } else { (c.shape_b, c.shape_a) };
        let top = self.shape_aabb(platform, self.sim_of(platform).transform()).lower.y;
        self.shape_aabb(other, self.sim_of(other).earlier_transform()).upper.y > top + 2.0 * LINEAR_SLOP
    }

    fn check(&self, c: &mut Contact) -> Option<u8> {
        let (a, b) = (c.body_a as usize, c.body_b as usize);
        if (self.states[a].flags | self.states[b].flags) & AWAKE == 0 {
            return Some(0);
        }
        let (shape_a, shape_b) = (&self.shapes[c.shape_a as usize], &self.shapes[c.shape_b as usize]);
        if !shape_a.fat.overlaps(shape_b.fat) {
            return Some(collide_result::PROCESSED | collide_result::DISJOINT);
        }
        if c.flags & SENSOR != 0 {
            let touching = self.sensor_overlap(c, self.sims[a].transform(), self.sims[b].transform());
            return Some(collide_result::PROCESSED | if touching { collide_result::TOUCHING } else { 0 });
        }
        if c.flags & TOUCHING == 0 && (shape_a.flags | shape_b.flags) & shape_flags::ONE_WAY != 0 {
            if self.passes_one_way(c, shape_a.has(shape_flags::ONE_WAY)) {
                return Some(collide_result::PROCESSED);
            }
        }
        c.gap_face().filter(|&face| self.is_still_apart(c, face)).map(|_| collide_result::PROCESSED)
    }

    fn is_still_apart(&self, c: &Contact, gap_face: u8) -> bool {
        let side = |id: i32| {
            let shape = &self.shapes[id as usize];
            (self.polygons.first(id), shape.count, shape.radius)
        };
        let xf_a = self.sims[c.body_a as usize].transform();
        let xf = inv_mul_transforms(xf_a, self.sims[c.body_b as usize].transform());
        has_gap(side(c.shape_a), side(c.shape_b), xf, gap_face)
    }

    fn collide(&self, c: &Contact) -> Result<Found, u8> {
        let (sa, sb) = (&self.sims[c.body_a as usize], &self.sims[c.body_b as usize]);
        let (a, b) = (self.polygon(c.shape_a), self.polygon(c.shape_b));
        collide_or_gap(&a, sa.transform(), &b, sb.transform()).map(|m| Found::new(&m, sa.c, sb.c))
    }

    #[inline]
    fn settle(&self, block: &mut Block<'_>, i: usize, found: &Result<Found, u8>) -> u8 {
        let found = match found {
            Ok(found) if !found.is_nothing() => found,
            Ok(_) => return block.part(i),
            Err(gap_face) => {
                let result = block.part(i);
                block.contacts[i].set_gap_face(*gap_face);
                return result;
            }
        };
        let count = replace(&mut block.contacts[i].points, found.count);
        let c = block.contacts[i];
        let place = c.place().unwrap_or_else(|| {
            let (a, b) = (&self.shapes[c.shape_a as usize], &self.shapes[c.shape_b as usize]);
            let touch = Touch {
                friction: (a.friction * b.friction).sqrt(),
                restitution: max(a.restitution, b.restitution),
                rolling_resistance: max(a.rolling_resistance, b.rolling_resistance),
                ..Touch::default()
            };
            add_touch(block.contacts, block.touches, i, touch);
            block.touches.len() - 1
        });
        block.touches[place].renew(count, found);
        if found.count == 0 {
            return collide_result::PROCESSED;
        }
        if !self.sims[c.body_a as usize].is_static() && !self.sims[c.body_b as usize].is_static() {
            return collide_result::PROCESSED | collide_result::TOUCHING;
        }
        let [p0, p1] = &found.points;
        let gap = if found.count > 1 { min(p0.separation, p1.separation) } else { p0.separation };
        let approaching = gap > 0.0 || c.flags & (TOUCHING | LEFT_OUT) != TOUCHING;
        block.contacts[i].flags &= !LEFT_OUT;
        collide_result::PROCESSED
            | collide_result::TOUCHING
            | collide_result::ON_STATIC
            | if approaching { collide_result::APPROACHING } else { 0 }
    }

    fn boxes(&self, c: &Contact) -> BoxPair<'_> {
        [(c.shape_a, c.body_a), (c.shape_b, c.body_b)]
            .map(|(shape, body)| (self.polygons.first(shape), &self.sims[body as usize]))
    }

    pub fn update_block(&self, mut block: Block<'_>, results: &mut Vec<u8>) {
        results.clear();
        let mut boxes = [0; BLOCK];
        let mut count = 0;
        for i in 0..block.contacts.len() {
            let c = &mut block.contacts[i];
            let result = self.check(c);
            let result = if result == Some(collide_result::PROCESSED) && c.place().is_some() {
                block.part(i)
            } else if let Some(result) = result {
                result
            } else if is_box(&self.shapes[c.shape_a as usize]) && is_box(&self.shapes[c.shape_b as usize]) {
                boxes[count] = i;
                count += 1;
                0
            } else {
                let found = self.collide(c);
                self.settle(&mut block, i, &found)
            };
            results.push(result);
        }
        for four in boxes[..count].chunks(LANES) {
            let pairs = from_fn(|lane| self.boxes(&block.contacts[four[lane.min(four.len() - 1)]]));
            let found = collide_boxes(&pairs);
            for (lane, &i) in four.iter().enumerate() {
                results[i] = self.settle(&mut block, i, &found.found(lane));
            }
        }
    }
}

pub(crate) struct Block<'a> {
    pub contacts: &'a mut [Contact],
    pub touches: &'a mut Vec<Touch>,
}

impl Block<'_> {
    fn part(&mut self, i: usize) -> u8 {
        drop_touch(self.contacts, self.touches, i);
        self.contacts[i].points = 0;
        collide_result::PROCESSED
    }
}

impl World {
    pub fn update_pairs(&mut self) {
        self.find_pairs();
        for &s in &self.moves {
            self.shapes[s as usize].flags &= !shape_flags::MOVED;
        }
        empty(&mut self.moves);
        let mut found = take(&mut self.found_pairs);
        for &(s, t) in &found {
            self.create_contact(s, t);
        }
        empty(&mut found);
        self.found_pairs = found;
    }

    fn create_contact(&mut self, s: i32, t: i32) {
        let key = pair_key(s, t);
        if self.pairs.find(key) != -1 || self.contacts.len() >= MAX_CONTACTS {
            return;
        }
        let circle_first = self.shapes[s as usize].count == 1 && self.shapes[t as usize].count > 1;
        let (shape_a, shape_b) = if circle_first { (t, s) } else { (s, t) };
        let (a, b) = (&self.shapes[shape_a as usize], &self.shapes[shape_b as usize]);
        let either = a.flags | b.flags;
        let sensor = if either & shape_flags::SENSOR != 0 { SENSOR } else { 0 };
        let events = if either & shape_flags::EVENTS != 0 { EVENTS } else { 0 };
        let contact = Contact {
            shape_a,
            shape_b,
            body_a: a.body,
            body_b: b.body,
            flags: sensor | events,
            ..Contact::default()
        };
        self.pairs.insert(key, self.contacts.len() as i32);
        self.contacts.push(contact, None);
    }

    pub(crate) fn destroy_contact(&mut self, i: usize) {
        let c = self.contacts[i];
        if c.flags & (TOUCHING | EVENTS) == TOUCHING | EVENTS {
            self.report(i, false, 0.0);
        }
        self.pairs.remove(pair_key(c.shape_a, c.shape_b));
        self.contacts.swap_remove(i);
        if let Some(moved) = self.contacts.list().get(i) {
            self.pairs.update(pair_key(moved.shape_a, moved.shape_b), i as i32);
        }
    }

    fn report(&mut self, i: usize, begins: bool, speed: f32) {
        let c = self.contacts[i];
        let event = ContactEvent {
            shape_a: c.shape_a,
            shape_b: c.shape_b,
            body_a: c.body_a,
            body_b: c.body_b,
            point: self.sims[c.body_a as usize].c + self.contacts.touch(i).points[0].anchor_a,
            speed,
        };
        let list = match (c.flags & SENSOR != 0, begins) {
            (false, true) => &mut self.begin_events,
            (false, false) => &mut self.end_events,
            (true, true) => &mut self.sensor_begin_events,
            (true, false) => &mut self.sensor_end_events,
        };
        list.push(event);
    }

    pub(crate) fn collide(&mut self, dt: f32) {
        self.dynamic_tree.rebuild();
        self.update_contacts();
        let mut results = take(&mut self.results);
        self.drop_contacts_behind_others(&mut results, dt);
        self.finish_collide(&results);
        self.results = results;
    }

    fn drop_contacts_behind_others(&mut self, results: &mut [u8], dt: f32) {
        let mut found = take(&mut self.static_contacts);
        found.clear();
        let mut approaching = 0;
        for (i, &result) in results.iter().enumerate() {
            if result & collide_result::ON_STATIC != 0 {
                found.push(StaticContact { contact: i as i32, previous: -1 });
                approaching |= result & collide_result::APPROACHING;
            }
        }
        if approaching != 0 {
            let mut last = take(&mut self.last_static_contact);
            last.resize(self.shapes.len(), -1);
            self.leave_out_covered(results, &mut found, &mut last, dt);
            self.last_static_contact = last;
        }
        self.static_contacts = found;
    }

    fn leave_out_covered(&mut self, results: &mut [u8], found: &mut [StaticContact], last: &mut [i32], dt: f32) {
        let mut contacts = take(&mut self.contacts);
        let view = ContactView { bodies: self.bodies(), contacts: &contacts };
        for (k, link) in found.iter_mut().enumerate() {
            let shape = view.moving_shape(link.contact) as usize;
            link.previous = last[shape];
            last[shape] = k as i32;
        }
        let links = (&*found, &*last);
        for &StaticContact { contact, .. } in links.0 {
            let i = contact as usize;
            if results[i] & collide_result::APPROACHING != 0 && view.is_behind_another(contact, links, results, dt, 0) {
                results[i] |= collide_result::COVERED;
            }
        }
        for &StaticContact { contact, .. } in links.0 {
            let i = contact as usize;
            let view = ContactView { bodies: self.bodies(), contacts: &contacts };
            if results[i] & collide_result::COVERED != 0
                && view.is_behind_another(contact, links, results, dt, collide_result::COVERED)
            {
                contacts[i].flags |= LEFT_OUT;
                contacts[i].points = 0;
            }
        }
        let view = ContactView { bodies: self.bodies(), contacts: &contacts };
        for link in found {
            last[view.moving_shape(link.contact) as usize] = -1;
        }
        self.contacts = contacts;
    }

    fn finish_collide(&mut self, results: &[u8]) {
        for (i, &result) in results.iter().enumerate().rev() {
            if result & collide_result::PROCESSED == 0 {
                continue;
            }
            if result & collide_result::DISJOINT != 0 {
                self.destroy_contact(i);
                continue;
            }
            let c = &mut self.contacts[i];
            let was_touching = c.flags & TOUCHING != 0;
            let touching = result & collide_result::TOUCHING != 0;
            if touching {
                c.flags |= TOUCHING;
            } else {
                c.flags &= !(TOUCHING | LEFT_OUT);
            }
            if touching == was_touching {
                continue;
            }
            let c = *c;
            if touching {
                self.wake_sleeping(c.body_a);
                self.wake_sleeping(c.body_b);
            }
            if c.flags & EVENTS != 0 {
                let solid = touching && c.flags & (SENSOR | LEFT_OUT) == 0;
                self.report(i, touching, if solid { self.approach_speed(i) } else { 0.0 });
            }
        }
    }

    fn wake_sleeping(&mut self, body: i32) {
        if self.states[body as usize].flags & AWAKE == 0 {
            self.wake(body);
        }
    }

    fn approach_speed(&self, i: usize) -> f32 {
        let (c, touch) = (&self.contacts[i], self.contacts.touch(i));
        let (a, b) = (&self.states[c.body_a as usize], &self.states[c.body_b as usize]);
        let p = &touch.points[0];
        let relative = b.v + cross_sv(b.w, p.anchor_b) - a.v - cross_sv(a.w, p.anchor_a);
        -dot(relative, touch.normal)
    }

    pub fn contacts(&self) -> &Contacts {
        &self.contacts
    }

    pub fn contact_begin_events(&self) -> &[ContactEvent] {
        &self.begin_events
    }

    pub fn contact_end_events(&self) -> &[ContactEvent] {
        &self.end_events
    }

    pub fn sensor_begin_events(&self) -> &[ContactEvent] {
        &self.sensor_begin_events
    }

    pub fn sensor_end_events(&self) -> &[ContactEvent] {
        &self.sensor_end_events
    }

    pub fn contact_impulse(&self, shape_a: i32, shape_b: i32) -> f32 {
        if !self.is_live_shape(shape_a) || !self.is_live_shape(shape_b) {
            return 0.0;
        }
        let index = self.pairs.find(pair_key(shape_a, shape_b));
        if index < 0 { 0.0 } else { self.strongest_push(index as usize) }
    }

    pub fn visit_contact_impulses(&self, mut visit: impl FnMut(i32, i32, f32)) {
        for (i, c) in self.contacts.iter().enumerate() {
            if c.flags & (TOUCHING | SENSOR) != TOUCHING || !(self.is_awake(c.body_a) || self.is_awake(c.body_b)) {
                continue;
            }
            let impulse = self.strongest_push(i);
            if impulse > 0.0 {
                visit(c.body_a, c.body_b, impulse);
            }
        }
    }

    fn strongest_push(&self, i: usize) -> f32 {
        let points = &self.contacts.touch(i).points;
        let push = |k: usize| if usize::from(self.contacts[i].points) > k { points[k].max_normal_impulse } else { 0.0 };
        push(0) + push(1)
    }

    pub fn solver_stats(&self) -> SolverStats {
        let mut stats = SolverStats { bundles: self.solving.work.coloring.len(), ..SolverStats::default() };
        for c in self.contacts.iter() {
            if c.flags & (TOUCHING | SENSOR) == TOUCHING {
                stats.touching += 1;
                stats.one_point += usize::from(c.points == 1);
            }
        }
        stats.bundle_lanes = self.solving.work.coloring.slots().iter().filter(|&&slot| slot >= 0).count();
        stats
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SolverStats {
    pub touching: usize,
    pub one_point: usize,
    pub bundles: usize,
    pub bundle_lanes: usize,
}
