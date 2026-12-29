#![forbid(unsafe_code)]
#![allow(non_snake_case)]
use loom_scene_2d::{
    game::{PixelArt, PlatformerInput, SpriteClip, SpriteSheet},
    *,
};
fn seq(v: &[f32]) -> impl FnMut() -> f32 + '_ {
    let mut it = v.iter();
    move || *it.next().unwrap_or(&0.)
}
#[test]
fn testConfettiCountsKeepTheirDefaultsAndBounds() {
    assert_eq!(emission_count(None, true), 80);
    assert_eq!(emission_count(None, false), 150);
    for (x, n) in [
        (7., 7),
        (120.5, 120),
        (5999.75, 5999),
        (6001., 6000),
        (1e9, 6000),
        (0., 1),
        (-9., 1),
        (0.4, 1),
        (1., 1),
        (f64::NAN, 150),
        (f64::INFINITY, 150),
    ] {
        assert_eq!(emission_count(Some(x), false), n);
    }
}
#[test]
fn testBurstPowerKeepsItsDefaultsAndBounds() {
    assert_eq!(burst_power(None), 900.);
    for (x, p) in [
        (2500., 2500.),
        (0., 0.),
        (-4., 0.),
        (1e9, 5000.),
        (3000., 3000.),
        (f64::NAN, 900.),
    ] {
        assert_eq!(burst_power(Some(x)), p)
    }
}
#[test]
fn testBurstPointNeedsFiniteNumbers() {
    for n in [None, Some(f64::NAN), Some(f64::INFINITY)] {
        assert_eq!(particle_point(n), None)
    }
    for x in [12., -3.5, 1e9] {
        assert_eq!(particle_point(Some(x)), Some(x as f32));
    }
}
#[test]
fn testBurstGenerationKeepsTheRandomOrderAndIsReproducible() {
    let mut calls = 0;
    let [x, y, v, w] = burst(10., 20., 900., &mut || {
        calls += 1;
        0.5
    });
    assert_eq!(calls, 2);
    assert_eq!([x, y], [10., 20.]);
    assert!(v.abs() < 1e-4 && (w + 652.5).abs() < 1e-2);
    for (r, u) in [(1., 1.), (0., 0.), (0.2, 0.8)] {
        let p = burst(0., 0., 1000., &mut seq(&[r, u]));
        let a = -f32::from_bits(0x40490fda) / 2. + (r - 0.5) * 1.8;
        let s = 1000. * (0.45 + u * 0.55);
        assert!((p[2] - a.cos() * s).abs() < 1e-3 && (p[3] - a.sin() * s).abs() < 1e-3);
    }
    let seeded = |mut seed: u32| {
        burst(3., 4., 1234., &mut || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as f32 / 16777216.
        })
    };
    assert_eq!(seeded(7), seeded(7));
    assert_ne!(seeded(7)[2], seeded(8)[2]);
    assert_eq!(
        burst(3., 4., 1234., &mut seq(&[0.1, 0.7])),
        burst(3., 4., 1234., &mut seq(&[0.1, 0.7]))
    );
    assert_ne!(
        burst(3., 4., 1234., &mut || 0.1)[2],
        burst(3., 4., 1234., &mut || 0.2)[2]
    );
}
#[test]
fn testConfettiGenerationSpawnsAboveTheTopAndIsReproducible() {
    let mut n = 0;
    assert_eq!(
        confetti(200., &mut || {
            n += 1;
            0.25
        }),
        [50., -40., -50., 150.]
    );
    assert_eq!(n, 4);
    assert_eq!(confetti(80., &mut || 0.75), [60., -100., 50., 250.]);
    assert_eq!(confetti(0., &mut || 0.), [0., -10., -100., 100.]);
    let f = || confetti(320., &mut seq(&[0.1, 0.9, 0.3, 0.7]));
    assert_eq!(f(), f());
    for (x, y) in f().into_iter().zip([32., -118., -40., 240.]) {
        assert!((x - y).abs() < 1e-5)
    }
}
#[test]
fn testPaletteTakesAtMostEightResolvedThemeColors() {
    assert!(palette(&[]).is_empty());
    assert_eq!(
        palette(&[None, Some([1., 0., 0.]), None, Some([0., 1., 0.])]),
        [0xff0000, 0xff00]
    );
    assert_eq!(palette(&[Some([1., 0., 0.]); 12]), [0xff0000; 8]);
}
#[test]
fn testHeldKeysCancelOut() {
    let held = |keys: &[&str]| held_input(&keys.iter().map(|k| k.to_string()).collect());
    assert_eq!(held(&["left", "d"]), PlatformerInput::default());
    assert_eq!(
        held(&["a", "w", "s"]),
        PlatformerInput {
            walk: -1.,
            jump: true,
            down: true
        }
    );
}
#[test]
fn spriteAdmissionCaps() {
    let caps = SpriteBudget::default();
    let mut sheet = SpriteSheet::new("a", [2, 2], 2, vec![SpriteClip::new("idle", &[0], 1.)]);
    let mut art = PixelArt {
        width: 256,
        height: 256,
        ..Default::default()
    };
    assert!(caps.admits(&sheet, Some(&art), 63, 3 * 65536, false));
    assert!(!caps.admits(&sheet, Some(&art), 64, 0, true));
    assert!(!caps.admits(&sheet, None, 0, 0, false));
    assert!(!caps.admits(&sheet, Some(&art), 0, 3 * 65536 + 1, false));
    assert!(caps.admits(&sheet, Some(&art), 0, 4 * 65536, true));
    art.width += 1;
    assert!(!caps.admits(&sheet, Some(&art), 0, 0, false));
    art.width = 1;
    sheet.clips[0].frames.resize(65, 0);
    assert!(!caps.admits(&sheet, Some(&art), 0, 0, true));
    art.width = usize::MAX;
    assert!(!caps.admits(&sheet, Some(&art), 0, 0, true));
}
#[derive(Default)]
struct World {
    bodies: Vec<LetterBody>,
    joints: Vec<(i32, [f32; 2], f32, f32)>,
    shapes: Vec<[f32; 2]>,
    destroyed: Vec<i32>,
    woke: Vec<i32>,
}
impl LetterPhysics for World {
    fn create_letter(&mut self, p: [f32; 2], half: [f32; 2], _: &LetterSettings) -> Option<i32> {
        self.shapes.push(half);
        self.bodies.push(LetterBody {
            position: p,
            angle: 0.,
            velocity: [0.; 2],
            spin: 0.,
            shown: p,
            rotation: [1., 0.],
        });
        Some(self.bodies.len() as i32 - 1)
    }
    fn catch(&mut self, id: i32, anchor: [f32; 2], h: f32, d: f32) -> bool {
        self.joints.push((id, anchor, h, d));
        true
    }
    fn body(&self, id: i32, _: f32) -> Option<LetterBody> {
        self.bodies.get(id as usize).copied()
    }
    fn wake(&mut self, id: i32) {
        self.woke.push(id)
    }
    fn destroy(&mut self, id: i32) {
        self.destroyed.push(id)
    }
}
#[test]
fn letterLifecycle() {
    let mut world = World::default();
    let frames = [[2., 4., 8., 10.]; 2];
    let origin = [10., 20.];
    assert!(
        Letters::begin(
            &mut world,
            &frames,
            origin,
            2.,
            usize::MAX,
            2,
            Default::default(),
            0.
        )
        .is_none()
    );
    let mut set = Letters::begin(
        &mut world,
        &frames,
        origin,
        2.,
        0,
        2,
        Default::default(),
        0.,
    )
    .unwrap();
    assert_eq!(world.bodies[0].position, [8., 14.5]);
    assert_eq!(world.shapes, [[2., 2.5]; 2]);
    set.wake(&mut world);
    assert_eq!(world.woke, [0, 1]);
    for age in [0., 0.25, 0.26, 0.32] {
        assert_eq!(set.step(&mut world, [0., 10.], 2., 1., age).len(), 2);
    }
    assert_eq!(world.joints.len(), 2);
    assert_eq!(world.destroyed, [0, 1]);
    assert!(set.step(&mut world, [0., 10.], 2., 1., 0.39).is_empty());
    set.end(&mut world);
    assert_eq!(world.destroyed, [0, 1]);
}
#[test]
fn testConfigDefaultsAndBounds() {
    let d = LetterSettings::default().validated();
    assert_eq!(
        [d.hertz, d.damping, d.catch_after, d.gravity_scale],
        [5., 0.55, 1.2, 1.]
    );
    assert!(!d.collide);
    assert_eq!(
        [
            d.density,
            d.friction,
            d.restitution,
            d.linear_damping,
            d.angular_damping
        ],
        [1., 0.6, 0., 0., 0.05]
    );
    assert_eq!((d.category(), d.mask()), (0x20000000, 0));
    let low = LetterSettings {
        hertz: -5.,
        damping: -1.,
        gravity_scale: -500.,
        catch_after: -2.,
        collide: true,
        density: 0.,
        friction: -1.,
        restitution: -1.,
        linear_damping: -1.,
        angular_damping: -1.,
    }
    .validated();
    assert_eq!(
        [low.hertz, low.damping, low.catch_after, low.gravity_scale],
        [0.5, 0., 0., -100.]
    );
    assert_eq!(low.mask(), !low.category());
    assert_eq!(
        [
            low.density,
            low.friction,
            low.restitution,
            low.linear_damping,
            low.angular_damping
        ],
        [0.001, 0., 0., 0., 0.]
    );
    let high = LetterSettings {
        hertz: 3000.,
        damping: 3000.,
        gravity_scale: 3000.,
        catch_after: 3000.,
        collide: false,
        density: 3000.,
        friction: 3000.,
        restitution: 3000.,
        linear_damping: 3000.,
        angular_damping: 3000.,
    }
    .validated();
    assert_eq!(
        [
            high.hertz,
            high.damping,
            high.catch_after,
            high.gravity_scale
        ],
        [30., 10., 10., 100.]
    );
    assert_eq!(
        [
            high.density,
            high.friction,
            high.restitution,
            high.linear_damping,
            high.angular_damping
        ],
        [1000., 10., 1.5, 1000., 1000.]
    );
}
#[test]
fn testBeginGeometryAndRestCenter() {
    let mut w = World::default();
    let mut frames = [[10., 20., 40., 100.]; 10];
    frames[1] = [0.; 4];
    assert!(
        Letters::begin(
            &mut w,
            &frames,
            [5., 7.],
            50.,
            191,
            200,
            Default::default(),
            0.
        )
        .is_none()
    );
    let mut l = Letters::begin(
        &mut w,
        &frames,
        [5., 7.],
        50.,
        190,
        200,
        Default::default(),
        0.,
    )
    .unwrap();
    assert_eq!(w.bodies[0].position, [35. / 50., 77. / 50.]);
    assert_eq!(w.shapes[1], [0.001, 0.001]);
    l.end(&mut w);
}
#[test]
fn testCatchConditionsAndJointDefinition() {
    let mut w = World::default();
    let mut letters = Letters::begin(
        &mut w,
        &[[100., 200., 0., 0.]],
        [0.; 2],
        50.,
        0,
        10,
        Default::default(),
        0.,
    )
    .unwrap();
    for (velocity, y, age, expected) in [
        (-10., 200., 0.5, false),
        (0., 198.9, 0.5, false),
        (0., 199., 0.5, true),
    ] {
        w.bodies[0].position[1] = y / 50.;
        w.bodies[0].velocity[1] = velocity;
        letters.step(&mut w, [0., 30.], 50., 1., age);
        assert_eq!(!w.joints.is_empty(), expected);
    }
    let (id, p, h, d) = w.joints[0];
    assert_eq!(id, 0);
    assert_eq!((h, d), (5., 0.55));
    assert_eq!(p[0], 2.);
    let sag = 30. / (2. * f32::from_bits(0x40490fda) * 5.).powi(2);
    assert!((p[1] - (4. - sag)).abs() < 1e-5);
    for (v, y, age) in [(5., 220., 0.1), (-50., 20., 1.2f32 as f64)] {
        let mut w = World::default();
        let mut letters = Letters::begin(
            &mut w,
            &[[100., 200., 0., 0.]],
            [0.; 2],
            50.,
            0,
            10,
            Default::default(),
            0.,
        )
        .unwrap();
        w.bodies[0].position[1] = y / 50.;
        w.bodies[0].velocity[1] = v;
        letters.step(&mut w, [0., 30.], 50., 1., age);
        assert_eq!(w.joints.len(), 1);
    }
}
#[test]
fn testControllerWalksOnTheGroundAndJumps() {
    struct Floor {
        position: [f32; 2],
        velocity: [f32; 2],
    }
    impl ControllerPhysics for Floor {
        fn position(&self, _: i32) -> [f32; 2] {
            self.position
        }
        fn gravity(&self) -> f32 {
            20.
        }
        fn cast(
            &self,
            _: BodyFilter,
            half: [f32; 2],
            from: [f32; 2],
            by: [f32; 2],
            _: bool,
        ) -> Option<game::CastHit> {
            if by[1] <= 0. {
                return None;
            }
            let fraction = (4.5 - from[1] - half[1]) / by[1];
            (fraction <= 1. && fraction >= -0.00001)
                .then(|| game::CastHit::new(fraction.max(0.), [0., -1.], 1))
        }
        fn move_body(&mut self, _: i32, v: [f32; 2], _: bool) {
            self.velocity = v
        }
    }
    let mut w = Floor {
        position: [0., 3.9],
        velocity: [0.; 2],
    };
    let mut c = Controller::new(
        BodyFilter {
            id: 2,
            category: 1,
            mask: u32::MAX,
        },
        [10.; 2],
        10.,
        w.position,
        true,
        |k| match k {
            "speed" => Some(50.),
            "jumpHeight" => Some(20.),
            _ => None,
        },
    )
    .unwrap();
    let run = |w: &mut Floor, c: &mut Controller, held: &[&str], steps| {
        let keys = held_input(&held.iter().map(|k| k.to_string()).collect());
        for _ in 0..steps {
            c.step(1. / 120., keys, w);
            for i in 0..2 {
                w.position[i] += w.velocity[i] / 120.;
            }
        }
    };
    run(&mut w, &mut c, &[], 60);
    assert!(c.state.grounded);
    run(&mut w, &mut c, &["d"], 120);
    assert!((w.position[0] - 5.).abs() < 0.5);
    assert_eq!(c.state.mode.name(), "run");
    let floor = w.position[1];
    run(&mut w, &mut c, &["space"], 20);
    assert!(w.position[1] < floor - 0.5);
    c.keys = false;
    let x = w.position[0];
    run(&mut w, &mut c, &[], 120);
    run(&mut w, &mut c, &["d"], 60);
    assert!((w.position[0] - x).abs() < 0.6);
    assert!(c.state.grounded);
    assert!(c.state.facing >= 0.);
}
#[test]
fn testPlatformerActionsKeepTheirTargetsAfterRemovingAndAddingControllers() {
    let make = |id| {
        Controller::new(
            BodyFilter {
                id,
                category: 1,
                mask: u32::MAX,
            },
            [8.; 2],
            50.,
            [0.; 2],
            false,
            |_| None,
        )
        .unwrap()
    };
    let mut runners = Controllers::default();
    for i in 0..3 {
        runners.set(make(i));
    }
    let velocity = |r: &Controllers, id| r.get(id).map(|c| c.record([0.; 2], 50.).velocity[0]);
    assert_eq!(velocity(&runners, 2), Some(0.));
    runners.remove(1);
    assert_eq!(velocity(&runners, 1), None);
    runners
        .get_mut(2)
        .unwrap()
        .set_velocity([42., 0.], 50., false);
    assert_eq!(velocity(&runners, 2), Some(42.));
    assert_eq!(velocity(&runners, 0), Some(0.));
    runners.set(make(1));
    runners
        .get_mut(1)
        .unwrap()
        .set_velocity([-30., 0.], 50., false);
    assert_eq!(velocity(&runners, 1), Some(-30.));
    assert_eq!(velocity(&runners, 2), Some(42.));
}

#[test]
fn controller_clips_respect_the_end_of_a_non_looping_animation() {
    let mut wave = SpriteClip::new("wave", &[0, 1], 10.);
    wave.repeats = false;
    let fall = SpriteClip::new("fall", &[2], 1.);
    let sheet = SpriteSheet::new("hero", [8, 8], 3, vec![wave, fall]);
    let mut animator = game::SpriteAnimator::new(0);
    assert!(!follow_body_clip(&mut animator, &sheet, Some(1)));
    animator.advance(0.25, &sheet, |_, _| {}, |_| {});
    assert!(animator.finished());
    assert!(!follow_body_clip(&mut animator, &sheet, Some(usize::MAX)));
    assert!(follow_body_clip(&mut animator, &sheet, Some(1)));
    assert_eq!(animator.frame(&sheet), 2);
    assert!(!follow_body_clip(&mut animator, &sheet, Some(1)));
}
