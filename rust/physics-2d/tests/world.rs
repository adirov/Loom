#![forbid(unsafe_code)]

use loom_physics_2d::admission::WorldDef;
use loom_physics_2d::geometry::Geometry;
use loom_physics_2d::joints::{JointDef, JointType};
use loom_physics_2d::math::{Transform, V2, length};
use loom_physics_2d::types::{BodyDef, BodyType, ShapeDef};
use loom_physics_2d::world::World;

const DT: f32 = 1.0 / 60.0;

fn at(x: f32, y: f32) -> V2 {
    V2::new(x, y)
}

fn add(world: &mut World, kind: BodyType, position: V2, width: f32, height: f32) -> i32 {
    let body = world.create_body(&BodyDef::new(kind, position));
    assert!(world.add_shape(body, &Geometry::rectangle(width, height), &ShapeDef::default()) >= 0);
    body
}

fn world_with_floor() -> World {
    let mut world = World::new(WorldDef::default());
    add(&mut world, BodyType::Static, at(0.0, -0.5), 40.0, 1.0);
    world
}

fn run(world: &mut World, steps: usize) {
    for _ in 0..steps {
        world.step(DT, 4);
    }
}

#[test]
fn box_comes_to_rest_and_sleeps_until_it_is_pushed() {
    let mut world = world_with_floor();
    let body = add(&mut world, BodyType::Dynamic, at(0.0, 2.0), 1.0, 1.0);
    run(&mut world, 240);
    assert!((world.position(body).y - 0.5).abs() < 0.02);
    assert!(!world.is_awake(body));
    assert!(world.is_sleeping());
    let rest = world.position(body);
    run(&mut world, 60);
    assert_eq!(world.position(body), rest);
    world.apply_linear_impulse(body, at(3.0, 0.0), None);
    assert!(world.is_awake(body));
    run(&mut world, 10);
    assert!(world.position(body).x > rest.x);
}

#[test]
fn falling_asleep_takes_no_new_memory() {
    let mut world = world_with_floor();
    let boxes: Vec<i32> =
        (0..10).map(|i| add(&mut world, BodyType::Dynamic, at(0.0, 0.5 + i as f32), 1.0, 1.0)).collect();
    run(&mut world, 5);
    let bytes = world.memory_bytes();
    run(&mut world, 240);
    assert!(boxes.iter().all(|&body| !world.is_awake(body)));
    assert_eq!(world.memory_bytes(), bytes);
}

#[test]
fn stack_stands_and_keeps_its_buffers() {
    let mut world = world_with_floor();
    let boxes: Vec<i32> =
        (0..10).map(|i| add(&mut world, BodyType::Dynamic, at(0.0, 0.5 + i as f32), 1.0, 1.0)).collect();
    world.configure(WorldDef { enable_sleep: false, ..WorldDef::default() });
    run(&mut world, 120);
    let bytes = world.memory_bytes();
    run(&mut world, 240);
    assert_eq!(world.memory_bytes(), bytes);
    for (i, &body) in boxes.iter().enumerate() {
        let p = world.position(body);
        assert!(p.x.abs() < 0.05 && (p.y - 0.5 - i as f32).abs() < 0.1, "box {i} is at {p:?}");
    }
}

#[test]
fn a_pile_on_several_workers_takes_no_new_memory() {
    let mut world = World::new(WorldDef { workers: 4, ..WorldDef::default() });
    add(&mut world, BodyType::Static, at(0.0, -0.5), 80.0, 1.0);
    for row in 0..40 {
        for i in 0..40 - row {
            let x = (i as f32 - (39 - row) as f32 * 0.5) * 1.05;
            add(&mut world, BodyType::Dynamic, at(x, 0.5 + row as f32), 1.0, 1.0);
        }
    }
    run(&mut world, 15);
    let held = world.memory_report();
    for step in 0..60 {
        run(&mut world, 1);
        assert!(world.contacts().len() > 2048);
        assert_eq!(world.memory_report(), held, "step {step}");
    }
}

#[test]
fn bullet_stops_at_a_thin_wall() {
    let shoot = |enable_continuous| {
        let mut world = World::new(WorldDef { gravity: V2::ZERO, enable_continuous, ..WorldDef::default() });
        add(&mut world, BodyType::Static, V2::ZERO, 0.02, 10.0);
        let shot = world.create_body(&BodyDef {
            linear_velocity: at(300.0, 0.0),
            bullet: true,
            ..BodyDef::new(BodyType::Dynamic, at(-3.0, 0.0))
        });
        world.add_shape(shot, &Geometry::circle(0.1), &ShapeDef::default());
        run(&mut world, 30);
        world.position(shot).x
    };
    assert!(shoot(true) < 0.0);
    assert!(shoot(false) > 0.0);
}

#[test]
fn bullet_sweeps_match_across_wall_types_and_workers() {
    let shoot = |workers, obstacle: BodyDef| {
        let mut world = World::new(WorldDef { gravity: V2::ZERO, workers, ..WorldDef::default() });
        let shots: [_; 64] = std::array::from_fn(|i| {
            let shot = world.create_body(&BodyDef {
                linear_velocity: at(300.0, 0.0),
                bullet: true,
                ..BodyDef::new(BodyType::Dynamic, at(-3.0, i as f32 - 32.0))
            });
            world.add_shape(shot, &Geometry::circle(0.1), &ShapeDef::default());
            shot
        });
        let wall = world.create_body(&obstacle);
        world.add_shape(wall, &Geometry::rectangle(0.02, 80.0), &ShapeDef::default());
        world.step(DT, 4);
        shots.map(|shot| {
            let p = world.position(shot);
            [p.x.to_bits(), p.y.to_bits(), world.angle(shot).to_bits()]
        })
    };
    let fixed = BodyDef::new(BodyType::Static, V2::ZERO);
    let dynamic = BodyDef::new(BodyType::Dynamic, V2::ZERO);
    let kinematic = BodyDef::new(BodyType::Kinematic, V2::ZERO);
    let expected = shoot(1, fixed);
    assert!(expected.iter().all(|p| (-0.2..0.0).contains(&f32::from_bits(p[0]))));
    let sleeping = BodyDef { awake: false, ..dynamic };
    let flagged = BodyDef { bullet: true, ..kinematic };
    for wall in [fixed, dynamic, sleeping, kinematic, flagged] {
        for workers in [1, 4] {
            assert_eq!(shoot(workers, wall), expected, "{wall:?}, {workers} workers");
        }
    }
}

#[test]
fn one_way_platform_lets_bodies_up_and_holds_them_from_above() {
    let mut world = World::new(WorldDef { gravity: at(0.0, 10.0), ..WorldDef::default() });
    let platform = world.create_body(&BodyDef::new(BodyType::Static, V2::ZERO));
    let one_way = ShapeDef { one_way: true, ..ShapeDef::default() };
    world.add_shape(platform, &Geometry::rectangle(8.0, 0.2), &one_way);
    let jumper = world.create_body(&BodyDef {
        linear_velocity: at(0.0, -9.0),
        ..BodyDef::new(BodyType::Dynamic, at(0.0, 2.0))
    });
    world.add_shape(jumper, &Geometry::rectangle(0.5, 0.5), &ShapeDef::default());
    let mut highest = f32::INFINITY;
    for _ in 0..240 {
        world.step(DT, 4);
        highest = highest.min(world.position(jumper).y);
    }
    assert!(highest < -1.0);
    assert!((world.position(jumper).y + 0.35).abs() < 0.03);
}

#[test]
fn distance_joint_keeps_its_length() {
    let mut world = World::new(WorldDef::default());
    let anchor = world.create_body(&BodyDef::new(BodyType::Static, V2::ZERO));
    let load = add(&mut world, BodyType::Dynamic, at(3.0, 0.0), 0.4, 0.4);
    let rope = world.create_joint(&JointDef { length: 3.0, ..JointDef::new(JointType::Distance, anchor, load) });
    for _ in 0..300 {
        world.step(DT, 4);
        assert!((length(world.position(load)) - 3.0).abs() < 0.03);
    }
    assert!(length(world.joint_reaction_force(rope)) > 0.0);
    world.destroy_joint(rope);
    run(&mut world, 60);
    assert!(length(world.position(load)) > 3.5);
}

#[test]
fn touches_begin_and_end_in_pairs() {
    let mut world = world_with_floor();
    let gate = world.create_body(&BodyDef::new(BodyType::Static, at(0.0, 2.0)));
    let sensor = ShapeDef { sensor: true, ..ShapeDef::default() };
    world.add_shape(gate, &Geometry::rectangle(2.0, 0.5), &sensor);
    let ball = world.create_body(&BodyDef::new(BodyType::Dynamic, at(0.0, 4.0)));
    let bouncy = ShapeDef { restitution: 0.9, ..ShapeDef::default() };
    world.add_shape(ball, &Geometry::circle(0.25), &bouncy);
    let (mut touches, mut visits) = ((0, 0), (0, 0));
    for i in 0..400 {
        if i == 390 {
            world.destroy_body(ball);
        }
        world.step(DT, 4);
        for event in world.contact_begin_events() {
            assert!(event.speed > 0.0);
        }
        touches.0 += world.contact_begin_events().len();
        touches.1 += world.contact_end_events().len();
        visits.0 += world.sensor_begin_events().len();
        visits.1 += world.sensor_end_events().len();
    }
    assert!(touches.0 > 2 && visits.0 > 1);
    assert!(touches.0 - touches.1 <= 1);
    assert_eq!(visits.0, visits.1);
}

#[test]
fn bad_ids_and_numbers_change_nothing() {
    let mut world = world_with_floor();
    let body = add(&mut world, BodyType::Dynamic, at(0.0, 0.5), 1.0, 1.0);
    let before = (world.transform(body), world.linear_velocity(body), world.memory_bytes());
    let nan = at(f32::NAN, 0.0);
    for id in [-1, 2, i32::MIN, i32::MAX] {
        world.set_transform(id, V2::ZERO, 0.0);
        world.set_linear_velocity(id, at(1.0, 0.0));
        world.apply_force(id, at(1.0, 0.0), None);
        world.wake(id);
        world.sleep(id);
        world.destroy_body(id);
        world.destroy_joint(id);
        world.set_joint_target(id, V2::ZERO);
        assert_eq!(world.add_shape(id, &Geometry::circle(1.0), &ShapeDef::default()), -1);
        assert_eq!(world.create_joint(&JointDef::new(JointType::Weld, id, body)), -1);
        assert_eq!(world.transform(id), Transform::IDENTITY);
        assert_eq!((world.shape_body(id), world.shape_count(id), world.mass(id)), (-1, 0, 0.0));
    }
    world.set_transform(body, nan, 0.0);
    world.set_linear_velocity(body, nan);
    world.apply_linear_impulse(body, at(1.0, 0.0), Some(nan));
    assert_eq!(world.create_body(&BodyDef::new(BodyType::Dynamic, nan)), -1);
    assert!(world.last_admission_error().is_some());
    assert_eq!(world.ray_cast_closest(nan, V2::ZERO, u32::MAX), None);
    for dt in [f32::NAN, 0.0, -1.0, 2.0] {
        world.step(dt, 4);
    }
    assert_eq!(world.step_count(), 0);
    assert_eq!((world.transform(body), world.linear_velocity(body), world.memory_bytes()), before);
}

#[test]
fn freed_slots_are_used_again() {
    let mut world = world_with_floor();
    let first = add(&mut world, BodyType::Dynamic, at(0.0, 3.0), 1.0, 1.0);
    run(&mut world, 5);
    for _ in 0..50 {
        world.destroy_body(first);
        assert_eq!(world.body_count(), 1);
        assert_eq!(add(&mut world, BodyType::Dynamic, at(0.0, 3.0), 1.0, 1.0), first);
        run(&mut world, 5);
    }
    assert_eq!(world.body_slots(), 2);
}

#[test]
fn queries_find_the_nearest_body() {
    let mut world = World::new(WorldDef::default());
    let near = add(&mut world, BodyType::Static, at(2.0, 0.0), 1.0, 1.0);
    let far = add(&mut world, BodyType::Dynamic, at(5.0, 0.0), 1.0, 1.0);
    let hit = world.ray_cast_closest(V2::ZERO, at(10.0, 0.0), u32::MAX).unwrap();
    assert_eq!((hit.body, hit.point, hit.normal), (near, at(1.5, 0.0), at(-1.0, 0.0)));
    assert_eq!(world.query_point(at(5.2, 0.3), u32::MAX), Some(far));
    assert_eq!(world.query_point(at(3.5, 0.0), u32::MAX), None);
    assert_eq!(world.region(at(6.0, 1.0), at(0.0, -1.0), 8), [near, far]);
    let cast = world.shape_cast(&Geometry::circle(0.5), Transform::IDENTITY, at(10.0, 0.0), u32::MAX);
    assert!(cast.is_some_and(|(body, fraction)| body == near && (fraction - 0.1).abs() < 0.01));
}
