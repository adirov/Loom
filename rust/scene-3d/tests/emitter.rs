#![forbid(unsafe_code)]
#![allow(non_snake_case)]
use loom_raster_3d::math::dot;
use loom_scene_3d::*;
fn run(s: EmitterSpec, n: usize, m: Matrix) -> Emitter {
    let mut e = Emitter::new(&s);
    for _ in 0..n {
        e.advance(1. / 60., m, 8000)
    }
    e
}
fn spec(rate: f32, life: f32) -> EmitterSpec {
    EmitterSpec {
        rate,
        life: [life; 2],
        ..Default::default()
    }
}
#[test]
fn testBirthRateAndLifeSettleOnASteadyCount() {
    let mut e = run(spec(20., 2.), 30, IDENTITY);
    assert_eq!(e.particles().len(), 10);
    for _ in 0..270 {
        e.advance(1. / 60., IDENTITY, 8000)
    }
    assert!(e.particles().len().abs_diff(40) <= 1);
    assert!(e.particles().iter().all(|p| p.age < p.life));
    assert!(e.active());
}
#[test]
fn testWarmUpFillsTheFirstFrameWithoutAClock() {
    let mut e = Emitter::new(&EmitterSpec {
        warm_up: 3.,
        ..spec(20., 2.)
    });
    e.advance(0., IDENTITY, 8000);
    let n = e.particles().len();
    assert!(n.abs_diff(40) <= 1);
    e.advance(0., IDENTITY, 8000);
    assert_eq!(e.particles().len(), n);
    let mut cold = Emitter::new(&spec(20., 2.));
    cold.advance(0., IDENTITY, 8000);
    assert!(cold.particles().is_empty())
}
#[test]
fn testTheSameSeedRepeatsAndANewOneRestarts() {
    let positions = |seed| {
        run(
            EmitterSpec {
                seed,
                direction: None,
                area: [1.; 3],
                life: [1., 3.],
                ..spec(30., 1.)
            },
            60,
            IDENTITY,
        )
        .particles()
        .iter()
        .map(|p| p.position)
        .collect::<Vec<_>>()
    };
    assert_eq!(positions(1), positions(1));
    assert_ne!(positions(1), positions(2));
    let mut e = run(spec(30., 5.), 60, IDENTITY);
    assert_eq!(e.particles().len(), 30);
    e.update(&EmitterSpec {
        seed: 2,
        ..spec(30., 5.)
    });
    assert!(e.particles().is_empty())
}
#[test]
fn testDirectionSpreadAndGravityMoveParticlesInTheScene() {
    let world = Pose {
        position: [3., 0., 0.],
        rotation: [0., 0., 90.],
        ..Default::default()
    }
    .matrix();
    for p in run(
        EmitterSpec {
            velocity: [2.; 2],
            ..spec(10., 10.)
        },
        60,
        world,
    )
    .particles()
    {
        assert!((p.velocity[0] + 2.).abs() < 1e-4);
        assert!((p.position[0] - (3. - 2. * p.age)).abs() < 1e-3)
    }
    let mut max = 0f32;
    for p in run(
        EmitterSpec {
            direction: Some([0., 0., 2.]),
            spread: 30.,
            ..spec(200., 10.)
        },
        60,
        IDENTITY,
    )
    .particles()
    {
        let l = dot(p.velocity, p.velocity).sqrt();
        assert!((l - 2.).abs() < 1e-3);
        max = max.max((p.velocity[2] / l).min(1.).acos() * 180. / PI)
    }
    assert!(max > 20. && max < 30.01);
    let p = run(
        EmitterSpec {
            velocity: [0.; 2],
            gravity: [0., -2., 0.],
            ..spec(1., 10.)
        },
        180,
        IDENTITY,
    )
    .particles()[0];
    assert!((p.velocity[1] + 2. * p.age).abs() < 0.05);
}
#[test]
fn testAreaEmitsFromTheSurfaceOrTheVolume() {
    let inside = |volume| {
        run(
            EmitterSpec {
                volume,
                area: [2.; 3],
                velocity: [0.; 2],
                ..spec(300., 10.)
            },
            60,
            IDENTITY,
        )
        .particles()
        .iter()
        .filter(|p| p.position.iter().all(|v| v.abs() < 0.999))
        .count()
    };
    assert_eq!(inside(false), 0);
    assert!(inside(true) > 250)
}
#[test]
fn testAVortexTurnsParticlesAroundItsAxisAndARadialFieldPushesThemAway() {
    let field = |name, s, h| Field::new(name, [0.; 3], [0., 1., 0.], s, h);
    let v = field("vortex", 2., None).unwrap();
    assert_eq!(v.acceleration([3., 0., 0.]), [0., 0., -6.]);
    assert_eq!(v.acceleration([0.; 3]), [0.; 3]);
    let r = field("radial", 4., Some([6.; 3])).unwrap();
    assert_eq!(r.acceleration([0., 2., 0.])[1], 1.);
    assert_eq!(r.acceleration([0., 4., 0.]), [0.; 3]);
    assert!(field("magnet", 1., None).is_none())
}
#[test]
fn testCurvesAndSheetsShapeTheDrawnInstance() {
    let s = EmitterSpec {
        size_curve: Keys::new(&[(0., [0.; 4]), (0.5, [1.; 4]), (1., [0.; 4])]),
        opacity_curve: Keys::new(&[(0., [1.; 4]), (1., [0.; 4])]),
        frames: [4, 2],
        fps: 3.,
        stretch: 0.5,
        ..spec(1., 4.)
    };
    let instance = |age| {
        s.instance(Particle {
            position: [1., 2., 3.],
            velocity: [0., 2., 0.],
            color: [0.5, 0.5, 0.5, 1.],
            age,
            life: 4.,
            size: 2.,
            angle: 0.,
        })
    };
    assert_eq!(instance(1.).place, [1., 2., 3., 1.]);
    assert_eq!(instance(2.).place[3], 2.);
    assert_eq!(instance(1.).color, [0.5, 0.5, 0.5, 0.75]);
    assert_eq!(instance(1.).motion[1], 1.);
    assert_eq!(instance(0.5).extra, [1.5, 4., 2., 0.]);
    assert_eq!(instance(3.).extra[0], 1.)
}
#[test]
fn testVariationStaysInRange() {
    let c = linear(u32::MAX);
    for (a, b) in [(-5., 0.), (5., 1.)] {
        assert_eq!(varied(c, [0., 0., 0., a])[3], b)
    }
    let turned = varied([1., 0., 0., 1.], [1. / 3., 0., 0., 0.]);
    assert_eq!(turned[1], 1.);
    assert_eq!(turned[0], 0.)
}
fn crowd(n: u32, s: &EmitterSpec, trust: Trust, show: bool) -> Scene {
    let mut scene = Scene::new(trust);
    let mut commands = Vec::new();
    for index in 0..n {
        commands.push(Command::Add(
            None,
            Node {
                visible: show || index != 0,
                ..Default::default()
            },
        ));
        commands.push(Command::Emitter(
            Id {
                index,
                generation: 1,
            },
            Some(s),
        ))
    }
    scene.frame(0., 0., &commands, &mut NoPhysics);
    scene
}
#[test]
fn testShowingAnEmitterAgainSharesTheBudgetWithExistingParticles() {
    let mut s = crowd(
        2,
        &EmitterSpec {
            warm_up: 2.,
            ..spec(1000., 60.)
        },
        Trust::Untrusted,
        false,
    );
    assert_eq!(
        s.frame(0., 0., &[], &mut NoPhysics)
            .emitters()
            .next()
            .unwrap()
            .1
            .particles()
            .len(),
        1000
    );
    let f = s.frame(
        0.,
        0.,
        &[Command::Show(
            Id {
                index: 0,
                generation: 1,
            },
            true,
        )],
        &mut NoPhysics,
    );
    assert_eq!(
        f.emitters()
            .map(|(_, e)| e.particles().len())
            .collect::<Vec<_>>(),
        [1000, 0]
    );
}
#[test]
fn testBudgetsAndHostileValuesStayBounded() {
    let mut greedy = Emitter::new(&EmitterSpec {
        warm_up: 30.,
        ..spec(10000., 60.)
    });
    greedy.advance(0., IDENTITY, Trust::Untrusted.particles());
    assert_eq!(greedy.particles().len(), 1000);
    let mut s = crowd(
        20,
        &EmitterSpec {
            warm_up: 2.,
            ..spec(1000., 60.)
        },
        Trust::User,
        true,
    );
    let f = s.frame(0., 0., &[], &mut NoPhysics);
    assert_eq!(f.emitters().count(), 16);
    assert_eq!(
        f.emitters().map(|x| x.1.particles().len()).sum::<usize>(),
        4000
    );
    let mut e = Emitter::new(&EmitterSpec {
        image: "x".repeat(900),
        rate: f32::INFINITY,
        life: [-4.; 2],
        warm_up: 1e9,
        speed: f32::NAN,
        frames: [-3, 1000000000],
        area: [-5., f32::NAN, 1e12],
        size_curve: Keys::new(&[]),
        color_curve: Keys::new(&std::array::from_fn::<_, 40, _>(|i| (i as f32, [1.; 4]))),
        fields: vec![Field::new("vortex", [0.; 3], [0.; 3], 1., None).unwrap()],
        ..Default::default()
    });
    let s = e.spec();
    assert_eq!(s.image.len(), 200);
    assert!(s.rate.is_finite() && s.rate <= 10000. && s.speed.is_finite() && s.warm_up <= 30.);
    assert!(s.life[0] > 0.);
    assert_eq!(s.frames, [1, 64]);
    assert!(s.size_curve.is_none());
    assert_eq!(s.color_curve.as_ref().unwrap().times().len(), 16);
    e.advance(0.1, IDENTITY, 100);
    assert!(e.particles().len() <= 100);
    assert!(
        e.particles()
            .iter()
            .all(|p| p.position.into_iter().all(f32::is_finite))
    )
}

#[test]
fn testExpiryKeepsTheLiveTailInBirthOrder() {
    let dt = 1. / 60.;
    for count in [63, 64, 65, 127, 128, 129, 8000] {
        let mut s = EmitterSpec {
            rate: 8000.,
            life: [1., 1.5],
            area: [3.; 3],
            velocity: [0.; 2],
            ..Default::default()
        };
        let mut e = Emitter::new(&s);
        e.advance(1., IDENTITY, count);
        assert_eq!(e.len(), count);
        s.rate = 0.;
        e.update(&s);
        let mut expected = e.particles();
        for _ in 0..91 {
            expected.retain_mut(|p| {
                p.age += dt;
                p.age < p.life
            });
            e.advance(dt, IDENTITY, count);
            assert_eq!(e.particles(), expected);
        }
        assert!(e.is_empty());
    }
}

#[test]
fn testChunkedFieldsMatchScalarAccelerationBitForBit() {
    let fields = vec![
        Field::new("radial", [0., 1., 0.], [0., 1., 0.], 5., None).unwrap(),
        Field::new("radial", [0., 1., 0.], [0., 1., 0.], 5., Some([2., 2., 2.])).unwrap(),
        Field::new("vortex", [0., 0., 0.], [0., 1., 0.], 3., None).unwrap(),
        Field::new("vortex", [0., 0., 0.], [0., 1., 0.], 3., Some([2., 2., 2.])).unwrap(),
    ];
    let gravity = [0., -9.8, 0.];
    let mut e = Emitter::new(&EmitterSpec {
        gravity,
        fields: fields.clone(),
        velocity: [1., 2.],
        area: [3., 3., 3.],
        volume: true,
        ..spec(2000., 5.)
    });
    e.advance(0.1, IDENTITY, 200);
    let before = e.particles();
    assert_eq!(before.len(), 200);
    let dt = 1. / 60.;
    e.advance(dt, IDENTITY, 200);
    let after = e.particles();
    for (p0, p1) in before.iter().zip(after.iter()) {
        let pos = [
            p0.position[0] + p0.velocity[0] * dt,
            p0.position[1] + p0.velocity[1] * dt,
            p0.position[2] + p0.velocity[2] * dt,
        ];
        let mut acc = gravity;
        for &f in &fields {
            let a = f.acceleration(pos);
            acc[0] += a[0];
            acc[1] += a[1];
            acc[2] += a[2];
        }
        let expected = [
            p0.velocity[0] + acc[0] * dt,
            p0.velocity[1] + acc[1] * dt,
            p0.velocity[2] + acc[2] * dt,
        ];
        for c in 0..3 {
            assert_eq!(p1.velocity[c].to_bits(), expected[c].to_bits());
        }
    }
}

#[test]
fn render_buffer_has_an_exact_length_and_matches_the_scene() {
    let mut emitter = Emitter::new(&EmitterSpec {
        volume: true,
        area: [2.; 3],
        frames: [4, 2],
        fps: 3.,
        stretch: 0.5,
        fields: vec![Field::new("radial", [0.; 3], [0., 1., 0.], 5., None).unwrap()],
        ..spec(8000., 1.)
    });
    let mut expected = Vec::new();
    assert!(emitter.write_instances(&mut []));
    for count in [1, 63, 64, 65, 513, 8000] {
        emitter.advance(1., IDENTITY, count);
        emitter.instances_into(&mut expected);
        assert_eq!(expected.len(), count);
        let mut output = vec![expected[0]; count + 1];
        assert!(!emitter.write_instances(&mut output[..count - 1]));
        assert!(!emitter.write_instances(&mut output));
        assert!(emitter.write_instances(&mut output[..count]));
        for (actual, wanted) in output.iter().zip(&expected) {
            assert_eq!(actual.place, wanted.place);
            assert_eq!(actual.motion, wanted.motion);
            assert_eq!(actual.color, wanted.color);
            assert_eq!(actual.extra, wanted.extra);
        }
    }
}

#[test]
fn plain_instances_match_the_scalar_calculation() {
    let s = EmitterSpec {
        area: [2.; 3],
        stretch: 0.125,
        size: [0.25, 1.5],
        ..spec(1000., 2.)
    };
    let emitter = run(s, 17, IDENTITY);
    let mut instances = Vec::new();
    emitter.instances_into(&mut instances);
    assert_eq!(instances.len(), emitter.len());
    for (i, actual) in instances.iter().enumerate() {
        let expected = emitter.spec().instance(emitter.particle(i));
        assert_eq!(actual.place, expected.place);
        assert_eq!(actual.motion, expected.motion);
        assert_eq!(actual.color, expected.color);
        assert_eq!(actual.extra, expected.extra);
    }
}
