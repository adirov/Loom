#![forbid(unsafe_code)]

use loom_physics_2d::admission::WorldDef;
use loom_physics_2d::geometry::Geometry;
use loom_physics_2d::joints::{JointDef, JointType};
use loom_physics_2d::math::V2;
use loom_physics_2d::physics_world::contact_flags::{SENSOR, TOUCHING};
use loom_physics_2d::types::{BodyDef, BodyType, ShapeDef};
use loom_physics_2d::world::World;
use std::collections::BTreeSet;

fn add(world: &mut World, kind: BodyType, x: f32, y: f32, width: f32, height: f32) -> i32 {
    let body = world.create_body(&BodyDef::new(kind, V2::new(x, y)));
    assert!(
        world.add_shape(
            body,
            &Geometry::rectangle(width, height),
            &ShapeDef::default()
        ) >= 0
    );
    body
}

fn block(world: &mut World, x: f32, y: f32) -> i32 {
    add(world, BodyType::Dynamic, x, y, 1., 1.)
}

fn ground(world: &mut World) {
    add(world, BodyType::Static, 0., -0.5, 200., 1.);
}

fn awake(world: &World) -> BTreeSet<i32> {
    (0..world.body_slots() as i32)
        .filter(|&id| world.is_awake(id))
        .collect()
}

fn expected_awake(world: &World) -> BTreeSet<i32> {
    let mut time: Vec<_> = world.sims().iter().map(|body| body.sleep_time).collect();
    let mut neighbours = vec![Vec::new(); time.len()];
    let dynamic = |body| world.is_valid(body) && world.body_type(body) == BodyType::Dynamic;
    let mut connect = |a: i32, b: i32| {
        if dynamic(a) && dynamic(b) {
            neighbours[a as usize].push(b);
            neighbours[b as usize].push(a);
        }
    };
    for contact in world.contacts().iter() {
        if contact.flags & (TOUCHING | SENSOR) != TOUCHING {
            continue;
        }
        let (a, b) = (contact.body_a, contact.body_b);
        connect(a, b);
        for (platform, rider) in [(a, b), (b, a)] {
            if world.body_type(platform) == BodyType::Kinematic
                && world.linear_velocity(platform) != V2::ZERO
            {
                time[rider as usize] = 0.;
            }
        }
    }
    for joint in world.joints().iter().filter(|j| j.alive) {
        connect(joint.body_a, joint.body_b);
        if joint.kind == JointType::Motor {
            time[joint.body_b as usize] = 0.;
        }
    }
    let mut expected = BTreeSet::new();
    let mut seen = BTreeSet::new();
    for id in 0..world.body_slots() as i32 {
        if world.body_type(id) == BodyType::Kinematic
            && world.is_awake(id)
            && time[id as usize] < 0.5
        {
            expected.insert(id);
        }
        if !dynamic(id) || !seen.insert(id) {
            continue;
        }
        let mut island = vec![id];
        let mut next = 0;
        while next < island.len() {
            let at = island[next] as usize;
            island.extend(
                neighbours[at]
                    .iter()
                    .copied()
                    .filter(|&body| seen.insert(body)),
            );
            next += 1;
        }
        if island
            .iter()
            .any(|&body| world.is_awake(body) && time[body as usize] < 0.5)
        {
            expected.extend(island);
        }
    }
    expected
}

#[test]
fn islands_sleep_and_wake_as_a_whole() {
    let mut world = World::new(WorldDef {
        enable_sleep: false,
        ..Default::default()
    });
    ground(&mut world);
    let mut boxes = Vec::new();
    for column in 0..12 {
        for row in 0..4 {
            boxes.push(block(
                &mut world,
                (column * 3 - 18) as f32,
                0.5 + row as f32,
            ));
        }
    }
    let lift = add(&mut world, BodyType::Kinematic, 24., 0.5, 1., 1.);
    let rider = block(&mut world, 24., 1.5);
    world.create_joint(&JointDef::new(JointType::Distance, boxes[3], boxes[7]));
    let motor = world.create_joint(&JointDef::new(JointType::Motor, boxes[11], boxes[15]));
    let (mut fell_asleep, mut woken_by_neighbour) = (0, 0);
    for step in 0..1200 {
        if step % 90 == 60 {
            world.wake(boxes[(step / 90 * 7) % boxes.len()]);
        }
        match step {
            200 => world.set_linear_velocity(lift, V2::new(0., 0.02)),
            500 => world.set_linear_velocity(lift, V2::ZERO),
            600 => world.destroy_joint(motor),
            700 => world.destroy_body(boxes[20]),
            800 => boxes.push(block(&mut world, 0., 12.)),
            _ => (),
        }
        world.step(1. / 60., 4);
        if world.awake_bodies().is_empty() {
            continue;
        }
        let before = awake(&world);
        let expected = expected_awake(&world);
        world.sleep_islands();
        let after = awake(&world);
        assert_eq!(after, expected, "step {step}");
        assert_eq!(world.awake_body_count(), expected.len(), "step {step}");
        fell_asleep += before.difference(&after).count();
        woken_by_neighbour += after.difference(&before).count();
    }
    assert!(fell_asleep > 50);
    assert!(woken_by_neighbour > 10);
    assert!(!world.is_awake(rider));
}

#[test]
fn step_skips_islands_at_rest() {
    let mut world = World::new(WorldDef::default());
    ground(&mut world);
    let resting: Vec<_> = (0..40)
        .map(|i| block(&mut world, (i * 2 - 40) as f32, 0.5))
        .collect();
    for _ in 0..120 {
        world.step(1. / 60., 4);
    }
    assert!(world.is_sleeping());
    let moving = block(&mut world, 60., 0.5);
    world.step(1. / 60., 4);
    for &id in &resting {
        world.set_island_parent(id, -7);
    }
    world.set_linear_velocity(moving, V2::new(1., 0.));
    world.step(1. / 60., 4);
    assert_eq!(world.awake_bodies(), [moving]);
    assert_eq!(world.solved_contacts().len(), 1);
    assert!(
        resting
            .iter()
            .all(|&id| world.island_parent(id) == -7 && !world.is_awake(id))
    );
}

#[test]
fn a_slow_motor_keeps_its_body_awake() {
    for kind in [JointType::Revolute, JointType::Wheel, JointType::Prismatic] {
        let mut world = World::new(WorldDef {
            gravity: V2::ZERO,
            ..Default::default()
        });
        let frame = world.create_body(&BodyDef::new(BodyType::Static, V2::ZERO));
        let driven = block(&mut world, 0., 0.);
        let mut definition = JointDef::new(kind, frame, driven);
        definition.enable_motor = true;
        definition.motor_speed = 0.02;
        definition.max_motor_torque = 100.;
        let joint = world.create_joint(&definition);
        for _ in 0..300 {
            world.step(1. / 60., 4);
        }
        let moved = if kind == JointType::Prismatic {
            world.position(driven).x
        } else {
            world.angle(driven)
        };
        assert!((moved - 0.1).abs() <= 0.002, "{kind:?}");
        assert!(world.is_awake(driven), "{kind:?}");
        world.set_motor_speed(joint, 0.);
        for _ in 0..60 {
            world.step(1. / 60., 4);
        }
        assert!(!world.is_awake(driven), "{kind:?}");
    }
}

#[test]
fn moving_dynamic_pairs_create_single_contact() {
    let mut world = World::new(WorldDef::default());
    for x in [0., 0.5] {
        add(&mut world, BodyType::Dynamic, x, 0., 0.5, 0.5);
    }
    world.update_pairs();
    assert_eq!(world.contacts().len(), 1);
}
