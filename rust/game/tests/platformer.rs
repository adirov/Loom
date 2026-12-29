use loom_game::{CastHit, PlatformerInput, PlatformerMode, PlatformerState, PlatformerTuning, PlatformerWorld, Point};
use std::f32::consts::PI;

#[derive(Clone, Copy)]
struct Block {
    low: Point,
    high: Point,
    one_way: bool,
    velocity: Point,
}

fn solid(low: Point, high: Point) -> Block {
    Block { low, high, one_way: false, velocity: [0.0; 2] }
}

fn thin(low: Point, high: Point) -> Block {
    Block { one_way: true, ..solid(low, high) }
}

struct Blocks(Vec<Block>);

impl PlatformerWorld for Blocks {
    fn cast(&self, half: Point, from: Point, by: Point, one_way: bool) -> Option<CastHit> {
        let mut best: Option<CastHit> = None;
        for (body, block) in (0..).zip(&self.0).filter(|(_, block)| !block.one_way || one_way) {
            let low = [block.low[0] - half[0], block.low[1] - half[1]];
            let high = [block.high[0] + half[0], block.high[1] + half[1]];
            if (0..2).all(|axis| from[axis] > low[axis] && from[axis] < high[axis]) {
                if block.one_way {
                    continue;
                }
                let length = by[0].hypot(by[1]);
                return Some(CastHit::new(0.0, by.map(|side| -side / length), body));
            }
            let (mut enter, mut leave, mut normal) = (f32::NEG_INFINITY, f32::INFINITY, [0.0; 2]);
            let mut misses = false;
            for axis in 0..2 {
                if by[axis].abs() < 1e-12 {
                    misses |= from[axis] <= low[axis] || from[axis] >= high[axis];
                    continue;
                }
                let (first, second) = ((low[axis] - from[axis]) / by[axis], (high[axis] - from[axis]) / by[axis]);
                if first.min(second) > enter {
                    enter = first.min(second);
                    normal = [0.0; 2];
                    normal[axis] = if first > second { 1.0 } else { -1.0 };
                }
                leave = leave.min(first.max(second));
            }
            let from_above = !block.one_way || normal[1] <= -0.5;
            let hits = !misses && enter <= leave && (0.0..=1.0).contains(&enter) && from_above;
            if hits && best.is_none_or(|best| enter < best.fraction) {
                let (velocity, one_way) = (block.velocity, block.one_way);
                best = Some(CastHit { fraction: enter, normal, body, velocity, one_way });
            }
        }
        best
    }
}

struct Ramp {
    normal: Point,
    floor: Blocks,
}

impl PlatformerWorld for Ramp {
    fn cast(&self, half: Point, from: Point, by: Point, one_way: bool) -> Option<CastHit> {
        let [x, y] = self.normal;
        let closing = -(x * by[0] + y * by[1]);
        let distance = 1.4 + x * (from[0] + half[0]) + y * (from[1] + half[1]);
        let hits = closing > 1e-6 && distance >= 0.0 && distance <= closing;
        let ramp = hits.then(|| CastHit::new(distance / closing, self.normal, 7));
        let floor = self.floor.cast(half, from, by, one_way);
        match (ramp, floor) {
            (Some(ramp), Some(floor)) if floor.fraction < ramp.fraction => Some(floor),
            (ramp, floor) => ramp.or(floor),
        }
    }
}

fn ramp(normal: Point) -> Ramp {
    Ramp { normal, floor: Blocks(vec![]) }
}

fn level() -> Blocks {
    Blocks(vec![
        solid([-50.0, 10.0], [50.0, 12.0]),
        thin([5.0, 7.5], [8.0, 7.8]),
        solid([12.0, 0.0], [13.0, 10.0]),
        solid([-20.0, -2.0], [-18.0, 10.0]),
    ])
}

const REST: PlatformerInput = PlatformerInput { walk: 0.0, jump: false, down: false };

fn near(a: f32, b: f32, accuracy: f32) -> bool {
    (a - b).abs() <= accuracy
}

struct Run<'a> {
    world: &'a Blocks,
    hz: f32,
    tuning: PlatformerTuning,
}

impl<'a> Run<'a> {
    fn new(world: &'a Blocks) -> Self {
        Self { world, hz: 120.0, tuning: PlatformerTuning::default() }
    }

    fn go(
        &self,
        state: &mut PlatformerState,
        steps: usize,
        input: impl Fn(usize) -> PlatformerInput,
        mut seen: impl FnMut(&PlatformerState),
    ) {
        for step in 0..steps {
            state.step(input(step), &self.tuning, 30.0, [0.4, 0.5], 1.0 / self.hz, self.world);
            seen(state);
        }
    }

    fn changes(
        &self,
        state: &mut PlatformerState,
        steps: usize,
        input: impl Fn(usize) -> PlatformerInput,
    ) -> Vec<&'static str> {
        let (mut changes, mut grounded) = (Vec::new(), state.grounded);
        self.go(state, steps, input, |state| {
            if state.landed {
                changes.push("land");
            }
            if grounded && !state.grounded {
                changes.push("fall");
            }
            grounded = state.grounded;
        });
        changes
    }
}

#[test]
fn a_jump_from_the_ground_needs_no_grace_time() {
    let world = level();
    for (coyote_time, jump_buffer) in [(0.0, 0.0), (0.0, 0.1), (0.1, 0.0)] {
        let tuning = PlatformerTuning { coyote_time, jump_buffer, air_jumps: 1, ..Default::default() };
        let run = Run { tuning, ..Run::new(&world) };
        let jump = |_| PlatformerInput { jump: true, ..REST };
        let mut state = PlatformerState::new([0.0, 5.0]);
        run.go(&mut state, 120, |_| REST, |_| {});
        assert!(state.grounded);
        run.go(&mut state, 1, jump, |_| {});
        assert!(state.jumped && state.velocity[1] < 0.0);
        assert_eq!(state.air_jumps, 1);
        run.go(&mut state, 1, jump, |_| {});
        assert!(!state.jumped);
    }
}

#[test]
fn lands_runs_and_stops_at_walls() {
    let world = level();
    let run = Run::new(&world);
    let mut state = PlatformerState::new([0.0, 5.0]);
    let mut landed = 0;
    run.go(&mut state, 120, |_| REST, |state| landed += usize::from(state.landed));
    assert!(state.grounded);
    assert_eq!((landed, state.mode), (1, PlatformerMode::Idle));
    assert!(near(state.position[1], 9.49, 0.002));
    run.go(&mut state, 360, |_| PlatformerInput { walk: 1.0, ..REST }, |_| {});
    assert!(near(state.position[0], 11.59, 0.01));
    assert_eq!((state.wall, state.velocity[0], state.grounded), (1.0, 0.0, true));
}

#[test]
fn the_time_a_jump_is_held_sets_its_height() {
    let world = level();
    let run = Run::new(&world);
    let apex = |held| {
        let mut state = PlatformerState::new([-10.0, 9.49]);
        run.go(&mut state, 5, |_| REST, |_| {});
        let mut top = state.position[1];
        let input = |step| PlatformerInput { jump: step < held, ..REST };
        run.go(&mut state, 240, input, |state| top = top.min(state.position[1]));
        9.49 - top
    };
    let (tap, hold) = (apex(2), apex(200));
    let speed = run.tuning.jump_speed;
    assert!(near(hold, speed * speed / 60.0, 0.15));
    assert!(tap < hold * 0.6 && tap > 0.3);
}

#[test]
fn early_presses_and_late_jumps() {
    let world = level();
    let run = Run::new(&world);
    let jumps = |run: &Run, from, steps, input: &dyn Fn(usize) -> PlatformerInput| {
        let (mut state, mut jumps) = (PlatformerState::new(from), 0);
        run.go(&mut state, steps, input, |state| jumps += usize::from(state.jumped));
        jumps
    };
    assert_eq!(jumps(&run, [-10.0, 7.0], 400, &|_| PlatformerInput { jump: true, ..REST }), 0);
    assert_eq!(jumps(&run, [-10.0, 9.0], 30, &|step| PlatformerInput { jump: step == 3, ..REST }), 1);

    let edge = [49.0, 9.49];
    let (mut state, mut on_ground) = (PlatformerState::new(edge), Vec::new());
    let walk = |_| PlatformerInput { walk: 1.0, ..REST };
    run.go(&mut state, 200, walk, |state| on_ground.push(state.grounded));
    let left = on_ground.iter().position(|grounded| !grounded).unwrap() + 1;
    let late = |step| PlatformerInput { walk: 1.0, jump: step == left + 4, down: false };
    let strict = Run { tuning: PlatformerTuning { coyote_time: 0.0, ..Default::default() }, ..Run::new(&world) };
    assert_eq!(jumps(&run, edge, left + 8, &late), 1);
    assert_eq!(jumps(&strict, edge, left + 8, &late), 0);
}

#[test]
fn each_drop_lands_on_the_next_floor() {
    let floor = |height: f32| Block { one_way: height < 8.0, ..solid([-50.0, height], [50.0, height + 0.04]) };
    let world = Blocks([6.0, 6.16, 6.5, 7.2, 8.0].map(floor).to_vec());
    for (walk, hz) in [(0.0, 30.0), (0.0, 60.0), (0.0, 120.0), (0.0, 240.0), (1.0, 60.0), (1.0, 120.0)] {
        let run = Run { hz, ..Run::new(&world) };
        let steps = (hz / 2.0) as usize;
        let mut state = PlatformerState::new([0.0, 5.2]);
        run.go(&mut state, steps, |_| PlatformerInput { walk, ..REST }, |_| {});
        for floor in 1..5 {
            run.go(&mut state, steps, |step| PlatformerInput { walk, jump: step == 0, down: true }, |_| {});
            assert_eq!(state.ground_body, floor, "walk {walk} at {hz} Hz");
        }
    }
}

#[test]
fn a_drop_from_a_moving_platform_lands_below_it() {
    let touched = |mut world: Blocks, speed: f32| {
        let (mut state, mut grounds) = (PlatformerState::new([0.0, 5.49]), Vec::new());
        for step in 0..90 {
            let input = PlatformerInput { walk: 0.0, jump: step == 12, down: true };
            Run::new(&world).go(&mut state, 1, |_| input, |_| {});
            if state.grounded && grounds.last() != Some(&state.ground_body) {
                grounds.push(state.ground_body);
            }
            world.0[0].low[1] += speed / 120.0;
            world.0[0].high[1] += speed / 120.0;
        }
        grounds
    };
    let lift = thin([-5.0, 6.0], [5.0, 6.1]);
    let below = thin([-5.0, 6.9], [5.0, 7.0]);
    let floor = solid([-5.0, 10.0], [5.0, 12.0]);
    for speed in [-2.0, 0.5, 2.0] {
        let lift = Block { velocity: [0.0, speed], ..lift };
        assert_eq!(touched(Blocks(vec![lift, below, floor]), speed), [0, 1], "speed {speed}");
    }
    assert_eq!(touched(Blocks(vec![lift, floor]), 1.0), [0, 1]);
}

#[test]
fn thin_platforms_let_through_from_below_and_on_request() {
    let world = level();
    let run = Run::new(&world);
    let (mut state, mut top) = (PlatformerState::new([6.5, 9.49]), 10.0_f32);
    run.go(&mut state, 3, |_| REST, |_| {});
    let jump = |step| PlatformerInput { jump: step < 60, ..REST };
    run.go(&mut state, 240, jump, |state| top = top.min(state.position[1]));
    assert!(top < 6.9 && state.grounded && state.ground_one_way);
    assert!(near(state.position[1], 6.99, 0.01));
    run.go(&mut state, 120, |step| PlatformerInput { walk: 0.0, jump: step == 2, down: true }, |_| {});
    assert!(state.grounded && !state.ground_one_way);
    assert!(near(state.position[1], 9.49, 0.01));
}

#[test]
fn stands_still_without_snapping() {
    let world = level();
    for (skin, hz) in [(0.01, 60.0), (0.01, 120.0), (0.0, 60.0), (0.0, 120.0)] {
        let run = Run { hz, tuning: PlatformerTuning { snap: 0.0, skin, ..Default::default() }, world: &world };
        for tenth in 0..10 {
            let mut state = PlatformerState::new([0.0, 5.0 + tenth as f32 * 0.1]);
            assert_eq!(run.changes(&mut state, 180, |_| REST), ["land"], "skin {skin} at {hz} Hz, {tenth}");
        }
    }
}

#[test]
fn walks_down_steps_as_high_as_the_snap() {
    for (snap, hz) in [(0.16, 60.0), (0.16, 120.0), (0.25, 60.0), (0.25, 120.0)] {
        let stair = |step| solid([step as f32 * 2.0, 3.0 + step as f32 * snap], [step as f32 * 2.0 + 2.0, 20.0]);
        let world = Blocks((0..20).map(stair).collect());
        let run = Run { hz, tuning: PlatformerTuning { snap, ..Default::default() }, world: &world };
        let mut state = PlatformerState::new([1.0, 2.4]);
        let changes = run.changes(&mut state, hz as usize * 5, |_| PlatformerInput { walk: 1.0, ..REST });
        assert_eq!(changes, ["land"], "snap {snap} at {hz} Hz");
        assert!(state.position[0] > 25.0);
    }
}

#[test]
fn a_drop_lands_once_on_the_floor_below() {
    let world = Blocks(vec![
        solid([-50.0, 10.0], [0.2, 12.0]),
        solid([0.2, 10.2], [50.0, 12.0]),
        thin([-5.0, 9.4], [5.0, 9.5]),
    ]);
    for (walk, hz) in [(0.0, 60.0), (0.0, 120.0), (1.0, 60.0), (1.0, 120.0)] {
        let run = Run { hz, ..Run::new(&world) };
        let mut state = PlatformerState::new([0.0, 8.5]);
        run.go(&mut state, 60, |_| REST, |_| {});
        assert!(state.ground_one_way);
        let changes = run.changes(&mut state, 60, |step| PlatformerInput { walk, jump: step == 0, down: true });
        assert_eq!(changes, ["fall", "land"], "walk {walk} at {hz} Hz");
        assert!(!state.ground_one_way);
    }
}

#[test]
fn a_moving_platform_carries() {
    let mut world = level();
    world.0[0].velocity = [2.0, 0.0];
    let mut state = PlatformerState::new([0.0, 9.49]);
    Run::new(&world).go(&mut state, 120, |_| REST, |_| {});
    assert!(near(state.position[0], 2.0, 0.05));

    let script = |step: usize| {
        let walk = if step % 90 < 50 { 1.0 } else { -0.5 };
        PlatformerInput { walk, jump: step % 70 < 20, down: false }
    };
    let world = level();
    let replay = || {
        let mut state = PlatformerState::new([-5.0, 3.0]);
        Run::new(&world).go(&mut state, 600, script, |_| {});
        state
    };
    assert_eq!(replay(), replay());
}

fn fly(velocity: Point, world: &impl PlatformerWorld, drop: f32, skin: f32) -> PlatformerState {
    let mut state = PlatformerState::new([0.0; 2]);
    (state.velocity, state.rising, state.drop) = (velocity, velocity[1] < 0.0, drop);
    let tuning = PlatformerTuning { air_acceleration: 0.0, skin, ..Default::default() };
    state.step(REST, &tuning, 0.0, [0.1, 0.1], 0.1, world);
    state
}

fn is_at(state: &PlatformerState, [x, y]: Point, accuracy: f32) -> bool {
    near(state.position[0], x, accuracy) && near(state.position[1], y, accuracy)
}

#[test]
fn a_diagonal_landing_meets_the_platform_it_crosses() {
    for one_way in [false, true] {
        let crossed = Block { one_way, ..solid([0.6, 1.0], [1.2, 1.1]) };
        let state = fly([20.0, 20.0], &Blocks(vec![crossed, solid([1.5, 1.8], [3.0, 2.0])]), 0.0, 0.01);
        assert!(is_at(&state, [2.0, 0.9], 0.011));
        assert!(!state.grounded && !state.landed);
        assert_eq!((state.velocity, state.ground_body), ([20.0, 0.0], -1));
    }
}

#[test]
fn a_diagonal_jump_meets_a_ceiling_but_no_thin_platform() {
    let ceiling = solid([0.6, -1.1], [1.2, -1.0]);
    let state = fly([20.0, -20.0], &Blocks(vec![ceiling]), 0.0, 0.01);
    assert!(is_at(&state, [2.0, -0.9], 0.011));
    assert_eq!((state.rising, state.velocity), (false, [20.0, 0.0]));
    let ceiling = Block { one_way: true, ..ceiling };
    assert_eq!(fly([20.0, -20.0], &Blocks(vec![ceiling]), 0.0, 0.01).position, [2.0, -2.0]);
}

#[test]
fn a_flight_misses_what_lies_above_it() {
    let state = fly([20.0, 20.0], &Blocks(vec![solid([1.0, -0.2], [1.1, 0.2])]), 0.0, 0.01);
    assert_eq!((state.position, state.wall, state.velocity), ([2.0, 2.0], 0.0, [20.0, 20.0]));
}

#[test]
fn a_slide_down_a_wall_lands_in_the_same_step() {
    let shelf = Block { velocity: [-2.0, 0.0], ..thin([0.0, 1.6], [1.0, 1.7]) };
    let world = Blocks(vec![solid([1.0, 0.6], [1.2, 2.0]), shelf]);
    let state = fly([20.0, 20.0], &world, 0.0, 0.01);
    assert!(is_at(&state, [0.9, 1.5], 0.011));
    assert!(state.landed && state.ground_one_way);
    assert_eq!((state.wall, state.velocity, state.landing_speed), (1.0, [0.0; 2], 20.0));
    assert_eq!((state.ground_body, state.ground_velocity, state.mode), (1, [-2.0, 0.0], PlatformerMode::Idle));
    let dropping = fly([20.0, 20.0], &world, 0.2, 0.01);
    assert!(!dropping.grounded);
    assert_eq!(dropping.wall, 1.0);
    assert!(near(dropping.position[1], 2.0, 0.011));
}

#[test]
fn a_floor_and_then_a_wall_keep_the_first_impact() {
    let world = Blocks(vec![solid([0.0, 1.0], [3.0, 2.0]), solid([1.6, 0.6], [2.0, 1.0])]);
    let state = fly([20.0, 20.0], &world, 0.0, 0.01);
    assert!(is_at(&state, [1.5, 0.9], 0.011));
    assert_eq!((state.wall, state.landed, state.landing_speed, state.velocity), (1.0, true, 20.0, [0.0; 2]));
}

#[test]
fn glancing_impacts_keep_their_distance_and_speed() {
    let landing = fly([20.0, 2.0], &Blocks(vec![solid([-1.0, 0.2], [3.0, 1.0])]), 0.0, 0.01);
    assert!(is_at(&landing, [2.0, 0.09], 0.0001));
    assert_eq!((landing.grounded, landing.landing_speed), (true, 2.0));
    let slide = fly([-2.0, 20.0], &Blocks(vec![solid([-1.0, -1.0], [-0.2, 3.0])]), 0.0, 0.01);
    assert!(is_at(&slide, [-0.09, 2.0], 0.0001));
    assert_eq!((slide.velocity, slide.wall), ([0.0, 20.0], -1.0));
}

#[test]
fn no_skin_still_finds_the_ground_at_the_end() {
    let state = fly([10.0, 10.0], &Blocks(vec![solid([-1.0, 1.1], [3.0, 2.0])]), 0.0, 0.0);
    assert_eq!((state.landed, state.position), (true, [1.0, 1.0]));
    assert_eq!((state.ground_body, state.landing_speed), (0, 10.0));
}

#[test]
fn a_ramp_that_can_be_walked_is_ground() {
    let world = ramp([-0.6, -0.8]);
    let state = fly([15.0, 20.0], &world, 0.0, 0.01);
    assert_eq!((state.landed, state.ground_normal, state.ground_body), (true, world.normal, 7));
    assert_eq!((state.landing_speed, state.velocity), (20.0, [15.0, 0.0]));
    assert!(state.position[0] > 0.9);
    assert!(near(0.6 * state.position[0] + 0.8 * state.position[1], 1.26, 0.011));
}

#[test]
fn walking_onto_a_steep_ramp_keeps_the_ground() {
    let (sin, cos) = (49.0 * PI / 180.0).sin_cos();
    let world = Ramp { normal: [-sin, -cos], floor: Blocks(vec![solid([-9.0, 1.0], [9.0, 2.0])]) };
    for speed in [1.0, 2.0, 3.0, 4.0, 5.0, 6.0] {
        let tuning = PlatformerTuning { snap: 0.0, speed, ..Default::default() };
        let (mut state, mut landings) = (PlatformerState::new([0.0, 0.8]), 0);
        for _ in 0..240 {
            state.step(PlatformerInput { walk: 1.0, ..REST }, &tuning, 30.0, [0.1, 0.1], 1.0 / 120.0, &world);
            landings += usize::from(state.landed);
        }
        assert_eq!(landings, 1, "speed {speed}");
        assert!(state.position[1] < 0.5, "speed {speed}");
    }
}

#[test]
fn a_steep_impact_turns_speed_and_way() {
    let state = fly([10.0, 20.0], &ramp([-0.8, -0.6]), 0.0, 0.01);
    assert!(!state.grounded);
    assert!(near(state.velocity[0], -6.0, 0.001) && near(state.velocity[1], 8.0, 0.001));
    assert!(is_at(&state, [0.408, 1.556], 0.011));
}
