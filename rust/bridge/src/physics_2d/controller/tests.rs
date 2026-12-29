use super::*;
use loom_game::{PlatformerState, PlatformerTuning, PlatformerWorld, Point};
use loom_physics_2d::{
    geometry::Geometry,
    types::{BodyDef, BodyType, ShapeDef},
};

const HALF: Point = [0.3, 0.4];

struct Casts<'a>(Physics<'a>);

impl PlatformerWorld for Casts<'_> {
    fn cast(&self, half: Point, from: Point, by: Point, one_way: bool) -> Option<CastHit> {
        self.0.cast(
            BodyFilter {
                id: -1,
                category: 1,
                mask: u32::MAX,
            },
            half,
            from,
            by,
            one_way,
        )
    }
}

fn add(world: &mut World, angle: f32, geometry: Geometry, one_way: bool) -> i32 {
    let body = world.create_body(&BodyDef {
        angle,
        ..BodyDef::new(BodyType::Static, V2::new(0.0, 0.0))
    });
    world.add_shape(
        body,
        &geometry,
        &ShapeDef {
            one_way,
            ..ShapeDef::default()
        },
    );
    body
}

fn slab(half_width: f32, half_height: f32, x: f32, y: f32) -> Geometry {
    Geometry::Box {
        half_width,
        half_height,
        center: V2::new(x, y),
        angle: 0.0,
        radius: 0.0,
    }
}

fn walk(
    world: &mut World,
    state: &mut PlatformerState,
    half: Point,
    tuning: PlatformerTuning,
    gravity: f32,
    input: impl Fn(usize) -> PlatformerInput,
    steps: usize,
    mut seen: impl FnMut(&PlatformerState),
) {
    let casts = Casts(Physics(RefCell::new(world)));
    for step in 0..steps {
        state.step(input(step), &tuning, gravity, half, 1.0 / 60.0, &casts);
        seen(state);
    }
}

fn go(world: &mut World, state: &mut PlatformerState, walk_to: f32, steps: usize) {
    let input = |_| PlatformerInput {
        walk: walk_to,
        jump: false,
        down: false,
    };
    walk(
        world,
        state,
        HALF,
        PlatformerTuning::default(),
        30.0,
        input,
        steps,
        |_| {},
    );
}

fn flat_platform(slope: Option<f32>) -> World {
    let mut world = World::default();
    add(&mut world, 0.0, slab(20.0, 0.1, 21.0, 1.1), true);
    if let Some(slope) = slope {
        let points = vec![
            V2::new(1.0, 1.0),
            V2::new(-9.0, 1.0 - 10.0 * slope),
            V2::new(-9.0, 1.0),
        ];
        add(
            &mut world,
            0.0,
            Geometry::Polygon {
                points,
                radius: 0.0,
            },
            false,
        );
    }
    world
}

#[test]
fn walking_down_a_slope_reaches_the_thin_platform_at_its_foot() {
    for slope in [0.1, 1.0 / 3.0, 0.6, 1.0_f32] {
        let mut world = flat_platform(Some(slope));
        let length = slope.hypot(1.0);
        let normal = [slope / length, -1.0 / length];
        for offset in 0..100 {
            let corner = -3.0 - offset as f32 * 0.0011;
            let start = [
                corner + HALF[0] + normal[0] * 0.01,
                1.0 - (1.0 - corner) * slope - HALF[1] + normal[1] * 0.01,
            ];
            let mut state = PlatformerState::new(start);
            (state.grounded, state.ground_normal) = (true, normal);
            go(&mut world, &mut state, 1.0, 90);
            assert!(
                state.ground_one_way && state.position[0] > 2.0,
                "{slope} {offset}"
            );
            assert!(
                (state.position[1] - (1.0 - HALF[1] - 0.005)).abs() <= 0.0061,
                "{slope} {offset}"
            );
        }
    }
}

#[test]
fn a_fall_from_any_height_lands_on_a_thin_platform() {
    let mut world = flat_platform(None);
    for offset in 0..400 {
        let mut state = PlatformerState::new([5.0, -1.0 + offset as f32 * 0.0007]);
        go(&mut world, &mut state, 0.0, 90);
        assert!(state.ground_one_way, "{offset}");
        assert!(
            (state.position[1] - (1.0 - HALF[1] - 0.005)).abs() <= 0.0061,
            "{offset}"
        );
    }
}

fn tilted_platform(world: &mut World, direction: f32) -> (i32, Point) {
    let (sine, cosine) = (std::f32::consts::PI / 9.0).sin_cos();
    let ramp = slab(2.0, 0.1, direction * (2.0 + sine), cosine + 0.1);
    (
        add(world, direction * std::f32::consts::PI / 9.0, ramp, true),
        [direction * sine, -cosine],
    )
}

#[test]
fn lands_and_walks_down_a_tilted_thin_platform() {
    for direction in [-1.0, 1.0_f32] {
        let mut world = World::default();
        let (platform, normal) = tilted_platform(&mut world, direction);
        let start = [2.0 * direction, 1.216];
        let mut state = PlatformerState::new(start);
        go(&mut world, &mut state, 0.0, 1);
        assert!(state.landed && state.ground_one_way);
        assert_eq!((state.ground_body, state.position), (platform, start));
        let mut walking = PlatformerState::new(start);
        (walking.grounded, walking.ground_normal) = (true, state.ground_normal);
        go(&mut world, &mut walking, direction, 12);
        assert!(walking.ground_one_way && walking.position[0] * direction > 2.5);
        assert!((walking.ground_normal[0] - normal[0]).abs() <= 0.0001);
        assert!((walking.ground_normal[1] - normal[1]).abs() <= 0.0001);
        let along = [
            walking.position[0] - start[0],
            walking.position[1] - start[1],
        ];
        assert!((along[0] * normal[0] + along[1] * normal[1]).abs() <= 0.005);
    }
}

#[test]
fn a_drop_from_a_tilted_thin_platform_lands_on_the_one_below() {
    for direction in [-1.0, 1.0_f32] {
        for move_to in [-1.0, 0.0, 1.0_f32] {
            let mut world = World::default();
            let (tilted, _) = tilted_platform(&mut world, direction);
            let flat = add(&mut world, 0.0, slab(20.0, 0.1, 0.0, 3.1), true);
            let mut state = PlatformerState::new([2.0 * direction, 1.1]);
            go(&mut world, &mut state, 0.0, 30);
            assert_eq!(state.ground_body, tilted);
            let mut landings = Vec::new();
            let input = |step| PlatformerInput {
                walk: move_to,
                jump: step == 0,
                down: true,
            };
            walk(
                &mut world,
                &mut state,
                HALF,
                PlatformerTuning::default(),
                30.0,
                input,
                45,
                |state| {
                    if state.landed {
                        landings.push(state.ground_body);
                    }
                },
            );
            assert_eq!(landings, [flat], "direction {direction}, move {move_to}");
        }
    }
}

#[test]
fn a_jump_rises_while_pressed_against_a_wall() {
    let mut world = World::default();
    add(&mut world, 0.0, slab(0.5, 0.5, 0.0, 0.0), false);
    let tuning = PlatformerTuning {
        jump_speed: 3.8,
        ..PlatformerTuning::default()
    };
    for side in [-1.0, 1.0_f32] {
        for gap in [-0.001, 0.0, 0.001, 0.004, 0.006, 0.01_f32] {
            let mut state = PlatformerState::new([side * (0.575 + gap), 0.2]);
            state.grounded = true;
            let input = |_| PlatformerInput {
                walk: -side,
                jump: true,
                down: false,
            };
            walk(
                &mut world,
                &mut state,
                [0.075, 0.075],
                tuning.clone(),
                18.0,
                input,
                6,
                |_| {},
            );
            assert!(state.position[1] < -0.05, "side {side}, gap {gap}");
            assert!(
                state.position[0].abs() >= 0.575 + gap.min(0.0) - 1e-5,
                "side {side}, gap {gap}"
            );
        }
    }
}
