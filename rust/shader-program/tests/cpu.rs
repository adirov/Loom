use loom_shader_program::*;

fn program(locals: Vec<Type>, body: Vec<Stmt>) -> Program {
    Program {
        kind: Kind::Fill,
        globals: vec![],
        global_values: vec![],
        functions: vec![Function { parameters: 0, locals, body, returns: Type::FLOAT4 }],
    }
}
fn color(x: Expr) -> Stmt {
    Stmt::Result(Some(Expr::Construct(Type::FLOAT4, vec![x])))
}
fn x() -> Expr {
    Expr::Swizzle(Box::new(Expr::Input(Input::Position)), vec![0])
}
fn op(k: Binary, a: Expr, b: Expr) -> Expr {
    Expr::Binary(k, Box::new(a), Box::new(b))
}

#[test]
fn row_handles_tail_and_changes_uniforms_without_rebuilding() {
    let p = program(
        vec![Type::FLOAT],
        vec![
            Stmt::Assign(0, vec![], op(Binary::Multiply, Expr::Input(Input::Time), Expr::Float(2.))),
            color(op(Binary::Add, Expr::Local(0), x())),
        ],
    );
    let mut m = Machine::<16>::new(&p).unwrap();
    assert!(m.uses(Input::Position));
    assert!(!m.uses(Input::Scale));
    let bytes = m.register_bytes();
    for time in [0.5, 1., -7.] {
        m.set(Input::Time, &[time]);
        let mut row = [[0.; 4]; 35];
        m.row(0.5, 0., 0.5, &mut row, &mut |_, _, _| [0.; 4]);
        for (i, v) in row.iter().enumerate() {
            assert_eq!(*v, [time * 2. + 0.5 + i as f32 * 0.5; 4])
        }
        assert_eq!(m.register_bytes(), bytes);
    }
}

#[test]
fn register_and_depth_limits_are_independent_of_packing() {
    let huge = Type { count: 256, ..Type::matrix(4) };
    let mut p = program(vec![huge; 63], vec![]);
    assert!(Machine::<4>::new(&p).is_ok());
    p.functions[0].locals.push(huge);
    assert_eq!(Machine::<4>::new(&p).unwrap_err(), "shader program does not fit the CPU evaluator");
    p.functions.clear();
    for i in 0..128 {
        let body = if i == 0 {
            vec![Stmt::Result(Some(Expr::Input(Input::Color)))]
        } else {
            vec![Stmt::Result(Some(Expr::Call(i - 1, vec![])))]
        };
        p.functions.push(Function { parameters: 0, locals: vec![], returns: Type::FLOAT4, body });
    }
    p.functions[0].body = vec![];
    p.functions[0].body.push(Stmt::Branch(Expr::Bool(true), vec![], vec![]));
    assert!(Machine::<4>::new(&p).is_ok());
    p.functions[0].body = vec![color(Expr::Float(1.))];
    assert_eq!(Machine::<4>::new(&p).unwrap_err(), "shader program does not fit the CPU evaluator");
    p.functions.pop();
    let mut m = Machine::<4>::new(&p).unwrap();
    assert_eq!(m.run(15), [[1.; 4]; 4]);
}

#[test]
fn branch_masks_and_texture_reads() {
    let cond = op(Binary::Less, x(), Expr::Float(3.));
    let p = program(
        vec![],
        vec![
            Stmt::Branch(
                cond,
                vec![Stmt::Result(Some(Expr::Sample(Image::Input1, Box::new(Expr::Input(Input::Position)), None)))],
                vec![],
            ),
            color(Expr::Float(-1.)),
        ],
    );
    let mut m = Machine::<8>::new(&p).unwrap();
    m.set_lanes(Input::Position, &[[1., 4., 2., 5., 0., 1., 3., 4.], [0.; 8]]);
    let mut read = vec![];
    let v = m.run_with(0b11110111, &mut |image, uv, detail| {
        assert_eq!(image, Image::Input1);
        assert!(matches!(detail, Detail::Step { .. }));
        read.push(uv[0]);
        [uv[0]; 4]
    });
    assert_eq!(read, [1., 2., 0., 1.]);
    assert_eq!(v[0], [1., -1., 2., 0., 0., 1., -1., -1.]);
    read.clear();
    let v = m.run_with(0b11111111, &mut |image, uv, detail| {
        assert_eq!(image, Image::Input1);
        assert!(matches!(detail, Detail::Step { .. }));
        read.push(uv[0]);
        [uv[0]; 4]
    });
    assert_eq!(read, [1., 2., 0., 1.]);
    assert_eq!(v[0], [1., -1., 2., -1., 0., 1., -1., -1.]);
}

#[test]
fn a_texture_read_knows_the_step_to_its_neighbours_and_an_explicit_level() {
    let part = |k| Expr::Swizzle(Box::new(Expr::Input(Input::Position)), vec![k]);
    let bent = Expr::Construct(Type::FLOAT2, vec![op(Binary::Multiply, part(0), part(0)), part(1)]);
    let read = |level| {
        let body = Stmt::Result(Some(Expr::Sample(Image::Input0, Box::new(bent.clone()), level)));
        let mut m = Machine::<8>::new(&program(vec![], vec![body])).unwrap();
        m.set_lanes(Input::Position, &[[0., 1., 2., 3., 0., 1., 2., 3.], [0., 0., 0., 0., 2., 2., 2., 2.]]);
        let mut found = vec![];
        m.run_with(0b10000100, &mut |_, _, detail| {
            found.push(detail);
            [0.; 4]
        });
        found
    };
    assert_eq!(
        read(None),
        [
            Detail::Step { across: [5., 0.], down: [0., 2.] },
            Detail::Step { across: [5., 0.], down: [0., 2.] },
        ]
    );
    assert_eq!(read(Some(Box::new(part(0)))), [Detail::Level(2.), Detail::Level(3.)]);
}

#[test]
fn constant_and_dynamic_arguments_share_one_updated_value() {
    let fixed = Expr::Argument(Box::new(Expr::Int(2)));
    let dynamic = Expr::Argument(Box::new(Expr::Convert(Scalar::Int, Box::new(x()))));
    let p = program(
        vec![Type::FLOAT4],
        vec![Stmt::Assign(0, vec![], fixed), Stmt::Result(Some(op(Binary::Add, Expr::Local(0), dynamic)))],
    );
    let mut m = Machine::<4>::new(&p).unwrap();
    m.set_lanes(Input::Position, &[[-10., 2., 7., 99.]]);
    for i in 0..8 {
        m.set_argument(i, [i as f32; 4])
    }
    assert_eq!(m.run(15), [[2., 4., 9., 9.]; 4]);
    m.set_argument(2, [3.; 4]);
    assert_eq!(m.run(15), [[3., 6., 10., 10.]; 4]);
}

#[test]
fn equal_zeros_and_nan_payloads() {
    let a = x();
    let b = Expr::Swizzle(Box::new(Expr::Input(Input::Position)), vec![1]);
    let p = program(
        vec![],
        vec![Stmt::Result(Some(Expr::Construct(
            Type::FLOAT4,
            vec![
                Expr::Intrinsic(Intrinsic::Min, vec![a.clone(), b.clone()]),
                Expr::Intrinsic(Intrinsic::Max, vec![a.clone(), b.clone()]),
                op(Binary::Add, a.clone(), b.clone()),
                op(Binary::Multiply, a, b),
            ],
        )))],
    );
    let mut m = Machine::<4>::new(&p).unwrap();
    let nan = f32::from_bits(0xffc00012);
    m.set_lanes(Input::Position, &[[-0., 0., nan, 1.], [0., -0., f32::NAN, nan]]);
    let v = m.run(15);
    assert_eq!(v[0].map(f32::to_bits), [-0f32, 0., nan, 1.].map(f32::to_bits));
    assert_eq!(v[1].map(f32::to_bits), [0f32, -0., nan, 1.].map(f32::to_bits));
    assert_eq!(v[2][2].to_bits(), nan.to_bits());
    assert_eq!(v[3][2].to_bits(), nan.to_bits());
    assert_eq!(v[2][..2], [0., 0.]);
    assert_eq!(v[3][0].to_bits(), (-0f32).to_bits());
    assert_eq!(v[3][1].to_bits(), (-0f32).to_bits());
    assert!(v[2][2..].iter().chain(&v[3][2..]).all(|x| x.is_nan()));
}

#[test]
fn nonfinite_literals_only_exist_in_typed_programs() {
    for x in [f32::INFINITY, f32::NEG_INFINITY, f32::NAN] {
        let p = program(vec![], vec![color(Expr::Float(x))]);
        let mut m = Machine::<8>::new(&p).unwrap();
        assert_eq!(m.run(255)[0].map(f32::to_bits), [x.to_bits(); 8]);
        assert_eq!(Program::decode(&p.encode().unwrap()).unwrap_err(), "bad shader float");
    }
}

#[test]
fn deepest_worker_call_chain() {
    let mut p = program(vec![], vec![color(Expr::Float(1.))]);
    for i in 0..126 {
        p.functions.push(Function {
            parameters: 0,
            locals: vec![],
            returns: Type::FLOAT4,
            body: vec![Stmt::Result(Some(Expr::Call(i, vec![])))],
        });
    }
    let mut m = Machine::<8>::new(&p).unwrap();
    let size = if cfg!(debug_assertions) { 16 << 20 } else { 1 << 20 };
    let job = std::thread::Builder::new().stack_size(size).spawn(move || m.run(255)).unwrap();
    assert_eq!(job.join().unwrap(), [[1.; 8]; 4]);
}

#[test]
fn masked_runs_retain_the_whole_store_until_a_lane_branches() {
    let cond = op(Binary::Greater, x(), Expr::Float(0.));
    for (e, expected) in [
        (x(), [-2., -4.]),
        (Expr::Intrinsic(Intrinsic::Sin, vec![x()]), [0., 0.]),
        (Expr::Convert(Scalar::Float, Box::new(Expr::Convert(Scalar::Int, Box::new(x())))), [0., 0.]),
        (Expr::Select(Box::new(cond.clone()), Box::new(x()), Box::new(Expr::Float(22.))), [-2., -4.]),
    ] {
        let p = program(vec![], vec![Stmt::Branch(cond.clone(), vec![color(e)], vec![])]);
        let mut m = Machine::<4>::new(&p).unwrap();
        m.set_lanes(Input::Position, &[[5., 6., 7., 8.]]);
        m.run(15);
        m.set_lanes(Input::Position, &[[1., -2., 3., -4.]]);
        m.run(5);
        m.set_lanes(Input::Position, &[[-9.; 4]]);
        let v = m.run(10)[0];
        assert_eq!([v[1], v[3]], expected);
    }
}

#[test]
fn index_cost_precedes_the_assigned_value() {
    let mut functions = vec![];
    for i in 0..6 {
        let value = if i == 0 { Expr::Int(1) } else { Expr::Call(i - 1, vec![]) };
        functions.push(Function {
            parameters: 0,
            locals: vec![Type::INT, Type::INT],
            returns: Type::INT,
            body: vec![
                Stmt::Result(Some(Expr::Int(0))),
                Stmt::Loop {
                    slot: 0,
                    start: 0,
                    count: if i == 0 { 2 } else { 1024 },
                    step: 1,
                    body: vec![Stmt::Assign(1, vec![], value)],
                },
            ],
        });
    }
    let mut p = program(
        vec![Type::FLOAT4],
        vec![Stmt::Assign(0, vec![PathStep::Index(Expr::Call(5, vec![]))], x()), Stmt::Result(Some(Expr::Local(0)))],
    );
    p.functions.splice(0..0, functions);
    assert_eq!(Machine::<4>::new(&p).unwrap().cost().to_bits(), 4851506000344124421);
}

#[test]
fn assigned_value_runs_before_a_conditional_index() {
    let sample =
        |image| Expr::Swizzle(Box::new(Expr::Sample(image, Box::new(Expr::Input(Input::Position)), None)), vec![0]);
    let choose = |yes, no| Expr::Select(Box::new(op(Binary::Less, x(), Expr::Float(0.))), Box::new(yes), Box::new(no));
    let index = Expr::Convert(Scalar::Int, Box::new(choose(sample(Image::Input1), Expr::Float(3.))));
    let value = choose(sample(Image::Input0), Expr::Float(5.));
    let p = program(
        vec![Type::FLOAT4],
        vec![Stmt::Assign(0, vec![PathStep::Index(index)], value), Stmt::Result(Some(Expr::Local(0)))],
    );
    let mut m = Machine::<4>::new(&p).unwrap();
    m.set_lanes(Input::Position, &[[-1., 1., -1., 1.]]);
    let mut reads = vec![];
    let out = m.run_with(15, &mut |image, _, _| {
        reads.push(image);
        [if image == Image::Input0 { 7. } else { 1. }; 4]
    });
    assert_eq!(reads, [Image::Input0; 4].into_iter().chain([Image::Input1; 4]).collect::<Vec<_>>());
    assert_eq!(out[1], [7., 0., 7., 0.]);
    assert_eq!(out[3], [0., 5., 0., 5.]);
    m.set_lanes(Input::Position, &[[1.; 4]]);
    assert_eq!(m.run_with(15, &mut |_, _, _| panic!("unselected sample"))[3], [5.; 4]);
}

#[test]
fn work_without_end_is_never_counted_as_none() {
    let assign = |value: Expr| Stmt::Assign(1, vec![], value);
    let call = |function: usize| assign(Expr::Call(function, vec![Expr::Float(1.)]));
    let turns = |slot: usize, count: usize, body: Vec<Stmt>| Stmt::Loop { slot, start: 0, count, step: 1, body };
    let waves: Vec<Function> = (0..52)
        .map(|i| {
            let step = if i == 0 { assign(Expr::Local(0)) } else { call(i - 1) };
            Function {
                parameters: 1,
                locals: vec![Type::FLOAT, Type::FLOAT, Type::INT, Type::INT],
                returns: Type::FLOAT,
                body: vec![turns(2, 1024, vec![turns(3, 64, vec![step; 16])]), Stmt::Result(Some(Expr::Local(1)))],
            }
        })
        .collect();
    for (mut body, has_end) in [
        (vec![call(51)], false),
        (vec![turns(2, 0, vec![call(51)]), call(51)], false),
        (vec![call(51), turns(2, 2, vec![assign(Expr::Float(1.))])], false),
        (vec![turns(2, 0, vec![call(51)])], true),
    ] {
        body.push(color(Expr::Local(1)));
        let mut p = program(vec![Type::FLOAT, Type::FLOAT, Type::INT], body);
        p.functions.splice(0..0, waves.clone());
        for cost in [p.work().unwrap(), Machine::<8>::new(&p).unwrap().cost()] {
            assert!(!cost.is_nan());
            assert_eq!(cost.is_finite(), has_end);
        }
    }
}

fn roots(count: usize, start: Expr) -> Expr {
    (0..count).fold(start, |e, _| Expr::Intrinsic(Intrinsic::Sqrt, vec![e]))
}

#[test]
fn work_that_never_runs_is_not_prepared() {
    let time = || Expr::Input(Input::Time);
    let mut unused = program(vec![], vec![color(roots(60, time()))]);
    let entry = vec![color(op(Binary::Add, time(), Expr::Float(1.)))];
    unused.functions.push(Function { parameters: 0, locals: vec![], returns: Type::FLOAT4, body: entry });
    let mut idle = program(vec![Type::INT, Type::FLOAT4], vec![]);
    idle.functions[0].body = vec![
        Stmt::Loop {
            slot: 0,
            start: 0,
            count: 0,
            step: 1,
            body: vec![Stmt::Assign(1, vec![], Expr::Construct(Type::FLOAT4, vec![roots(60, time())]))],
        },
        color(op(Binary::Add, time(), Expr::Float(1.))),
    ];
    for p in [unused, idle] {
        let mut m = Machine::<8>::new(&p).unwrap();
        let text = format!("{m:?}");
        let prepared = &text[text.find("prepare: ").unwrap()..text.find("frames: ").unwrap()];
        assert!(!prepared.contains("Sqrt"));
        for time in [0.5, 2.] {
            m.set(Input::Time, &[time]);
            assert_eq!(m.run(255)[0], [time + 1.; 8]);
        }
    }
}

#[test]
fn constants_are_worked_out_once_and_stay() {
    let mut p = program(vec![], vec![]);
    p.globals = vec![Type { count: 2, ..Type::FLOAT }, Type::FLOAT];
    let negated = |v| Expr::Unary(Unary::Negate, Box::new(Expr::Float(v)));
    p.global_values = vec![vec![negated(-3.), negated(-0.)], vec![Expr::Float(0.)]];
    let part = |i, k| Expr::Index(Box::new(Expr::Global(i)), Box::new(Expr::Int(k)));
    let sum = op(Binary::Add, op(Binary::Multiply, part(0, 0), Expr::Input(Input::Time)), part(0, 1));
    p.functions[0].body = vec![color(op(Binary::Add, op(Binary::Add, sum, Expr::Global(1)), x()))];
    let mut m = Machine::<4>::new(&p).unwrap();
    m.set(Input::Position, &[0.5, 0.5]);
    for time in [1., -2., 5., 5.] {
        m.set(Input::Time, &[time]);
        assert_eq!(m.run(15)[2], [time * 3. + 0.5; 4]);
    }
}

#[test]
fn a_return_in_a_nested_branch_or_loop_leaves_the_outer_else_alone() {
    let set = |v| Stmt::Assign(0, vec![], Expr::Float(v));
    let early = Stmt::Branch(op(Binary::Less, x(), Expr::Float(2.)), vec![color(Expr::Float(7.))], vec![]);
    let repeated = Stmt::Loop { slot: 1, start: 0, count: 2, step: 1, body: vec![early.clone()] };
    for inner in [early, repeated] {
        let p = program(
            vec![Type::FLOAT, Type::INT],
            vec![
                set(0.),
                Stmt::Branch(op(Binary::Greater, x(), Expr::Float(-1.)), vec![inner, set(1.)], vec![set(5.)]),
                color(Expr::Local(0)),
            ],
        );
        let mut m = Machine::<4>::new(&p).unwrap();
        m.set_lanes(Input::Position, &[[0., 1., 2., 3.], [0.; 4]]);
        assert_eq!(m.run(15)[0], [7., 7., 1., 1.]);
    }
}

#[test]
fn a_vector_assigned_from_its_own_swizzle_after_a_branch_keeps_every_component() {
    let v = Expr::Local(0);
    for order in [vec![1, 0], vec![1, 1], vec![0, 0]] {
        let p = program(
            vec![Type::FLOAT2],
            vec![
                Stmt::Assign(0, vec![], Expr::Input(Input::Position)),
                Stmt::Branch(Expr::Bool(true), vec![], vec![]),
                Stmt::Assign(0, vec![], Expr::Swizzle(Box::new(v.clone()), order.clone())),
                Stmt::Result(Some(Expr::Construct(Type::FLOAT4, vec![v.clone(), v.clone()]))),
            ],
        );
        let mut m = Machine::<4>::new(&p).unwrap();
        let at = [[1., 2., 3., 4.], [5., 6., 7., 8.]];
        m.set_lanes(Input::Position, &at);
        let (a, b) = (at[order[0] as usize], at[order[1] as usize]);
        assert_eq!(m.run(15), [a, b, a, b], "{order:?}");
    }
}

#[test]
fn a_value_read_after_an_interpreted_operation_is_not_lost_to_a_merged_copy() {
    let zero = || Expr::Convert(Scalar::Float, Box::new(Expr::Int(0)));
    let part = |c: Vec<u8>| Expr::Swizzle(Box::new(Expr::Local(0)), c);
    let p = program(
        vec![Type::FLOAT3],
        vec![
            Stmt::Assign(0, vec![], Expr::Unary(Unary::Negate, Box::new(Expr::Construct(Type::FLOAT3, vec![x()])))),
            Stmt::Assign(0, vec![PathStep::Swizzle(vec![1, 0, 2])], part(vec![0, 1, 0])),
            Stmt::Result(Some(Expr::Construct(Type::FLOAT4, vec![zero(), part(vec![1]), zero(), zero()]))),
        ],
    );
    let mut m = Machine::<4>::new(&p).unwrap();
    m.set_lanes(Input::Position, &[[1., 2., 3., 4.], [0.; 4]]);
    assert_eq!(m.run(15), [[0.; 4], [-1., -2., -3., -4.], [0.; 4], [0.; 4]]);
}

#[test]
fn points_of_a_partial_group_get_the_same_color_as_alone() {
    use Binary::*;
    let less = |a, b| op(Less, a, b);
    let programs = [
        program(
            vec![Type::FLOAT, Type::FLOAT, Type::INT],
            vec![
                Stmt::Assign(0, vec![], Expr::Intrinsic(Intrinsic::Sin, vec![Expr::Input(Input::Time)])),
                Stmt::Assign(1, vec![], op(Multiply, x(), Expr::Local(0))),
                Stmt::Loop {
                    slot: 2,
                    start: 0,
                    count: 12,
                    step: 1,
                    body: vec![
                        Stmt::Branch(less(Expr::Float(9.), Expr::Local(1)), vec![Stmt::Exit], vec![]),
                        Stmt::Branch(less(x(), Expr::Float(0.)), vec![Stmt::Skip], vec![]),
                        Stmt::Assign(1, vec![], op(Add, op(Multiply, Expr::Local(1), Expr::Float(1.5)), x())),
                    ],
                },
                color(Expr::Local(1)),
            ],
        ),
        program(
            vec![Type::FLOAT],
            vec![
                Stmt::Branch(
                    less(x(), Expr::Float(1.)),
                    vec![Stmt::Assign(0, vec![], Expr::Intrinsic(Intrinsic::Exp, vec![x()]))],
                    vec![
                        Stmt::Branch(less(Expr::Float(5.), x()), vec![color(Expr::Input(Input::Time))], vec![]),
                        Stmt::Assign(0, vec![], op(Divide, x(), Expr::Input(Input::Time))),
                    ],
                ),
                color(op(Subtract, Expr::Local(0), Expr::Input(Input::Time))),
            ],
        ),
    ];
    for (which, p) in programs.iter().enumerate() {
        let mut group = Machine::<4>::new(p).unwrap();
        let mut alone: [_; 4] = std::array::from_fn(|_| Machine::<1>::new(p).unwrap());
        for round in 0..400u32 {
            let mask = round.wrapping_mul(7) % 16;
            if round % 5 == 0 {
                let time = round as f32 * 0.37 - 20.;
                group.set(Input::Time, &[time]);
                alone.iter_mut().for_each(|m| m.set(Input::Time, &[time]));
            }
            let places = std::array::from_fn(|i| (round * 13 + i as u32 * 29) as f32 % 17. * 0.75 - 4.);
            group.set_lanes(Input::Position, &[places, [0.; 4]]);
            let colors = group.run(mask);
            for (i, one) in alone.iter_mut().enumerate().filter(|(i, _)| mask & (1 << i) != 0) {
                one.set_lanes(Input::Position, &[[places[i]], [0.]]);
                let expected = one.run(1);
                for (channel, [value]) in colors.iter().zip(expected) {
                    assert_eq!(channel[i].to_bits(), value.to_bits(), "program {which}, round {round}, point {i}");
                }
            }
        }
    }
}

#[test]
fn a_local_read_before_it_is_written_keeps_what_a_partial_group_left() {
    let cond = op(Binary::Less, x(), Expr::Float(1.));
    let sine = Stmt::Assign(0, vec![], Expr::Intrinsic(Intrinsic::Sin, vec![x()]));
    let body = vec![Stmt::Branch(cond, vec![sine], vec![]), color(Expr::Local(0))];
    let mut m = Machine::<4>::new(&program(vec![Type::FLOAT], body)).unwrap();
    for (places, mask) in [([0., 0.25, 0.5, 0.75], 15), ([0.5, 3., 0.5, 4.], 5)] {
        m.set_lanes(Input::Position, &[places, [0.; 4]]);
        m.run(mask);
    }
    m.set_lanes(Input::Position, &[[9.; 4], [0.; 4]]);
    let v = m.run(10)[0];
    assert_eq!([v[1], v[3]], [0., 0.]);
}

#[test]
fn a_part_written_alone_is_there_for_an_index_known_only_at_run_time() {
    let index = Expr::Convert(Scalar::Int, Box::new(x()));
    let part = |i: u8| {
        let value = op(Binary::Multiply, x(), Expr::Float(i as f32 + 0.5));
        Stmt::Assign(0, vec![PathStep::Swizzle(vec![i])], value)
    };
    let mut body: Vec<_> = (0..4).map(part).collect();
    body.push(color(Expr::Index(Box::new(Expr::Local(0)), Box::new(index))));
    let mut m = Machine::<4>::new(&program(vec![Type::FLOAT4], body)).unwrap();
    m.set_lanes(Input::Position, &[[0., 1., 2., 3.], [0.; 4]]);
    assert_eq!(m.run(15)[0], [0., 1.5, 5., 10.5]);
}

#[test]
fn a_local_read_before_it_is_written_keeps_what_the_last_run_left() {
    let body = vec![
        Stmt::Assign(1, vec![], op(Binary::Add, Expr::Local(0), Expr::Float(0.5))),
        Stmt::Assign(0, vec![], op(Binary::Multiply, x(), Expr::Float(2.))),
        color(Expr::Local(1)),
    ];
    let mut m = Machine::<4>::new(&program(vec![Type::FLOAT; 2], body)).unwrap();
    m.set_lanes(Input::Position, &[[1., 2., 3., 4.], [0.; 4]]);
    assert_eq!(m.run(15)[0], [0.5; 4]);
    assert_eq!(m.run(15)[0], [2.5, 4.5, 6.5, 8.5]);
}

#[test]
fn a_function_called_for_some_points_leaves_the_steps_to_the_others_as_they_are() {
    let called = |value: Expr| {
        let helper = Function {
            parameters: 1,
            locals: vec![Type::FLOAT; 2],
            body: vec![
                Stmt::Assign(1, vec![], op(Binary::Add, Expr::Local(0), Expr::Float(1.))),
                Stmt::Result(Some(value)),
            ],
            returns: Type::FLOAT4,
        };
        let near = op(Binary::Less, x(), Expr::Float(1.));
        let body = vec![
            Stmt::Branch(near, vec![Stmt::Result(Some(Expr::Call(0, vec![x()])))], vec![]),
            color(Expr::Float(7.)),
        ];
        let entry = Function { parameters: 0, locals: vec![], body, returns: Type::FLOAT4 };
        Program { functions: vec![helper, entry], ..program(vec![], vec![]) }
    };
    let places = [[0.5, 3., 4., 5.], [0.; 4]];
    let uv = Expr::Construct(Type::FLOAT2, vec![Expr::Local(1), Expr::Float(0.)]);
    let mut m = Machine::<4>::new(&called(Expr::Sample(Image::Input0, Box::new(uv), None))).unwrap();
    m.set_lanes(Input::Position, &places);
    let mut found = vec![];
    m.run_with(15, &mut |_, _, detail| {
        found.push(detail);
        [0.; 4]
    });
    assert_eq!(found, [Detail::Step { across: [-1.5, 0.], down: [-1.5, 0.] }]);
    let slope = Expr::Intrinsic(Intrinsic::Dfdx, vec![Expr::Local(1)]);
    let mut m = Machine::<4>::with_slopes(&called(Expr::Construct(Type::FLOAT4, vec![slope]))).unwrap();
    m.set_lanes(Input::Position, &places);
    assert_eq!(m.run(15)[0], [-1.5, 7., 7., 7.]);
}

#[test]
fn a_uniform_choice_reads_a_dynamic_argument_after_a_constant_one() {
    let fixed = |k| Expr::Argument(Box::new(Expr::Int(k)));
    let first = |e| Expr::Swizzle(Box::new(e), vec![0]);
    let dynamic = Expr::Argument(Box::new(Expr::Convert(Scalar::Int, Box::new(Expr::Input(Input::Time)))));
    let cond = op(Binary::Greater, first(fixed(1)), Expr::Float(0.));
    let choice = Expr::Select(Box::new(cond), Box::new(dynamic), Box::new(fixed(2)));
    let p = program(vec![], vec![Stmt::Result(Some(choice))]);
    let mut m = Machine::<4>::new(&p).unwrap();
    for i in 0..8 {
        m.set_argument(i, [i as f32 + 10.; 4])
    }
    for (time, choice, value) in [(3., 1., 13.), (5., 1., 15.), (5., -1., 12.)] {
        m.set(Input::Time, &[time]);
        m.set_argument(1, [choice; 4]);
        for mask in [15, 5] {
            let out = m.run(mask);
            for lane in (0..4).filter(|lane| mask & (1 << lane) != 0) {
                assert_eq!(out.map(|v| v[lane]), [value; 4]);
            }
        }
    }
}

fn lit_picture(level: Option<Box<Expr>>) -> Program {
    let bent = Expr::Intrinsic(Intrinsic::Sin, vec![x()]);
    let uv = Expr::Construct(Type::FLOAT2, vec![op(Binary::Multiply, bent, Expr::Float(3.)), Expr::Input(Input::Time)]);
    let first = Expr::Sample(Image::Input0, Box::new(uv.clone()), level);
    let second = Expr::Sample(Image::Input1, Box::new(uv), Some(Box::new(x())));
    let bright = op(Binary::Greater, x(), Expr::Float(2.));
    program(
        vec![Type::FLOAT4],
        vec![
            Stmt::Assign(0, vec![], first),
            Stmt::Branch(
                bright,
                vec![Stmt::Assign(0, vec![], op(Binary::Add, Expr::Local(0), second))],
                vec![Stmt::Assign(0, vec![], op(Binary::Multiply, Expr::Local(0), x()))],
            ),
            Stmt::Result(Some(Expr::Local(0))),
        ],
    )
}

#[test]
fn a_partial_group_reads_a_picture_only_at_its_own_points() {
    let p = lit_picture(None);
    let mut wide = Machine::<4>::without_steps(&p).unwrap();
    let mut one = Machine::<1>::new(&p).unwrap();
    wide.set(Input::Time, &[0.25]);
    one.set(Input::Time, &[0.25]);
    for at in [[0., 1., 2., 3.], [5., -1., 4., 0.5], [f32::NAN, 3., f32::INFINITY, 1.]] {
        for mask in [15, 1, 2, 5, 7, 8, 11, 14, 15] {
            let picture = |image: Image, uv: [f32; 2]| [uv[0] + image as u32 as f32, uv[1], uv[0] * uv[1], 1.];
            let mut reads = vec![];
            wide.set_lanes(Input::Position, &[at, [0.; 4]]);
            let v = wide.run_with(mask, &mut |image, uv, _| {
                reads.push((image as u32, uv.map(f32::to_bits)));
                picture(image, uv)
            });
            let mut expected = vec![];
            for i in (0..4).filter(|i| mask & (1 << i) != 0) {
                one.set(Input::Position, &[at[i], 0.]);
                let c = one.run_with(1, &mut |image, uv, _| {
                    expected.push((image as u32, uv.map(f32::to_bits)));
                    picture(image, uv)
                });
                assert_eq!(v.map(|v| v[i].to_bits()), c.map(|v| v[0].to_bits()), "{at:?} {mask} {i}");
            }
            reads.sort_unstable();
            expected.sort_unstable();
            assert_eq!(reads, expected);
        }
    }
}

#[test]
fn steps_between_the_points_of_a_partial_group_stay_as_they_are() {
    let mut m = Machine::<4>::new(&lit_picture(None)).unwrap();
    m.set_lanes(Input::Position, &[[0.5, 1., 1.5, 2.], [0.; 4]]);
    let mut found = vec![];
    m.run_with(1, &mut |_, _, detail| {
        found.push(detail);
        [0.; 4]
    });
    let near = 0.5f32.sin() * 3.;
    assert_eq!(found, [Detail::Step { across: [0. - near, 0.], down: [0. - near, 0.] }]);
}

#[test]
fn four_values_fill_a_group_of_any_width() {
    let sum = op(Binary::Add, x(), Expr::Input(Input::Time));
    let p = program(vec![], vec![color(sum)]);
    let mut m = Machine::<8>::new(&p).unwrap();
    m.set_fours(Input::Position, &[[1., 2., 3., 4.], [9.; 4], [7.; 4]]);
    for time in [0.5, 2.] {
        m.set_fours(Input::Time, &[[time; 4]]);
        assert_eq!(m.run(255)[0], [1., 2., 3., 4., 1., 2., 3., 4.].map(|v| v + time));
    }
}

struct Dice {
    state: u64,
    is_entry: bool,
}

impl Dice {
    fn roll(&mut self, n: u64) -> u64 {
        self.state = self.state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.state >> 33) % n
    }
    fn value(&mut self, helpers: usize, depth: u32) -> Expr {
        if depth == 0 || self.roll(5) == 0 {
            return match self.roll(5) {
                0 => Expr::Float(self.roll(9) as f32 * 0.5 - 2.),
                1 if self.is_entry => Expr::Input(Input::Time),
                2 if self.is_entry => x(),
                n => Expr::Local(n as usize % 3),
            };
        }
        let less = depth - 1;
        match self.roll(10) {
            0 if helpers > 0 => {
                let at = self.roll(helpers as u64) as usize;
                Expr::Call(at, vec![self.value(at, less), self.value(helpers, less)])
            }
            0 | 1 => op(Binary::Add, self.value(helpers, less), self.value(helpers, less)),
            2 => op(Binary::Multiply, self.value(helpers, less), Expr::Float(0.75)),
            3 => op(Binary::Subtract, self.value(helpers, less), self.value(helpers, less)),
            4 => Expr::Select(
                Box::new(self.question(helpers, less)),
                Box::new(self.value(helpers, less)),
                Box::new(self.value(helpers, less)),
            ),
            5 => Expr::Intrinsic(Intrinsic::Fract, vec![self.value(helpers, less)]),
            6 => Expr::Intrinsic(Intrinsic::Sign, vec![self.value(helpers, less)]),
            7 => Expr::Intrinsic(Intrinsic::Floor, vec![self.value(helpers, less)]),
            8 => {
                let whole = |x| Expr::Convert(Scalar::Uint, Box::new(x));
                let kinds = [Binary::Add, Binary::Multiply, Binary::Divide, Binary::Remainder];
                let kind = kinds[self.roll(4) as usize];
                let (a, b) = (whole(self.value(helpers, less)), whole(self.value(helpers, less)));
                Expr::Convert(Scalar::Float, Box::new(op(kind, a, b)))
            }
            _ => Expr::Intrinsic(Intrinsic::Max, vec![self.value(helpers, less), self.value(helpers, less)]),
        }
    }
    fn question(&mut self, helpers: usize, depth: u32) -> Expr {
        let less = depth.saturating_sub(1);
        match self.roll(if depth == 0 { 2 } else { 4 }) {
            0 => op(Binary::Less, self.value(helpers, less), self.value(helpers, less)),
            1 => op(Binary::Greater, Expr::Local(1), self.value(helpers, less)),
            2 => op(Binary::And, self.question(helpers, less), self.question(helpers, less)),
            _ => op(Binary::Or, self.question(helpers, less), self.question(helpers, less)),
        }
    }
    fn body(&mut self, helpers: usize, depth: u32, loops: usize) -> Vec<Stmt> {
        let count = 1 + self.roll(3);
        (0..count)
            .map(|_| match self.roll(if depth == 0 { 3 } else { 6 }) {
                4 => {
                    let question = self.question(helpers, 1);
                    let mut parts = [(); 2].map(|_| self.body(helpers, depth - 1, loops));
                    if !self.is_entry && self.roll(3) == 0 {
                        parts[self.roll(2) as usize].push(Stmt::Result(Some(Expr::Local(2))));
                    }
                    let [yes, no] = parts;
                    Stmt::Branch(question, yes, no)
                }
                5 if loops < 2 => {
                    let mut body = self.body(helpers, depth - 1, loops + 1);
                    if self.roll(3) == 0 {
                        let leave = if self.roll(2) == 0 { Stmt::Exit } else { Stmt::Skip };
                        body.insert(0, Stmt::Branch(self.question(helpers, 1), vec![leave], vec![]));
                    }
                    let round = Expr::Convert(Scalar::Float, Box::new(Expr::Local(3 + loops)));
                    body.push(Stmt::Assign(0, vec![], op(Binary::Add, Expr::Local(0), round)));
                    Stmt::Loop { slot: 3 + loops, start: -1, count: 1 + self.roll(11) as usize, step: 1, body }
                }
                n => Stmt::Assign(n as usize % 3, vec![], self.value(helpers, 3)),
            })
            .collect()
    }
}

#[test]
fn random_programs_with_functions_loops_and_choices_answer_alike_for_all_points_and_for_some() {
    let mut dice = Dice { state: 7, is_entry: false };
    for round in 0..600 {
        let helpers = dice.roll(4) as usize;
        let locals = vec![Type::FLOAT, Type::FLOAT, Type::FLOAT, Type::INT, Type::INT];
        let mut functions = vec![];
        dice.is_entry = false;
        for at in 0..helpers {
            let mut body = dice.body(at, 2, 0);
            if dice.roll(4) == 0 {
                let early = vec![Stmt::Result(Some(Expr::Local(1)))];
                body.push(Stmt::Branch(dice.question(at, 1), early, vec![]));
            }
            body.push(Stmt::Result(Some(dice.value(at, 2))));
            functions.push(Function { parameters: 2, locals: locals.clone(), body, returns: Type::FLOAT });
        }
        dice.is_entry = true;
        let starts = [x(), Expr::Float(0.5), Expr::Float(-1.)];
        let mut body: Vec<_> = (0..).zip(starts).map(|(i, v)| Stmt::Assign(i, vec![], v)).collect();
        body.extend(dice.body(helpers, 3, 0));
        body.push(color(op(Binary::Add, Expr::Local(0), Expr::Local(1))));
        functions.push(Function { parameters: 0, locals, body, returns: Type::FLOAT4 });
        let p = Program { functions, ..program(vec![], vec![]) };
        p.validate().unwrap();
        let mut m = Machine::<8>::new(&p).unwrap();
        let alone = Machine::<1>::new(&p).unwrap();
        assert_eq!(format!("{:?}", m.with_lanes::<1>()), format!("{alone:?}"), "program {round}");
        assert_eq!(format!("{:?}", alone.with_lanes::<8>()), format!("{m:?}"), "program {round}");
        for time in [0., 0.7, -1.3] {
            m.set(Input::Time, &[time]);
            let spots = std::array::from_fn(|i| i as f32 * 0.6 - 1.7 + time * 0.1);
            let mut run = |mask| {
                m.set_lanes(Input::Position, &[spots, [0.; 8]]);
                m.run(mask)[0]
            };
            let whole = run(0xff);
            for mask in [0x0f, 0xf0, 0x5a, 0x01, 0x80] {
                let some = run(mask);
                for i in (0..8).filter(|i| mask & 1 << i != 0) {
                    let is_same = whole[i].to_bits() == some[i].to_bits() || whole[i].is_nan() && some[i].is_nan();
                    assert!(is_same, "program {round} at {time}, point {i}: {} and {}", whole[i], some[i]);
                }
            }
        }
    }
}

#[test]
fn rounds_that_no_point_needs_are_counted_as_spared_work() {
    let round = Expr::Convert(Scalar::Float, Box::new(Expr::Local(0)));
    let searching = |slot, end: Expr, body: Vec<Stmt>| {
        let leave = Stmt::Branch(op(Binary::GreaterEqual, round.clone(), end), vec![Stmt::Exit], vec![]);
        Stmt::Loop { slot, start: 0, count: 100, step: 1, body: [vec![leave], body].concat() }
    };
    let whole = |body| Function { parameters: 0, locals: vec![Type::INT], body, returns: Type::FLOAT4 };
    let helper = whole(vec![searching(0, Expr::Float(9.), vec![]), color(round.clone())]);
    let entry = whole(vec![searching(0, x(), vec![]), color(op(Binary::Add, round.clone(), Expr::Call(0, vec![]))) ]);
    let p = Program { functions: vec![helper, entry], ..program(vec![], vec![]) };
    let mut m = Machine::<4>::with_priced_loops(&p, &[1000, 1]).unwrap();
    m.set_lanes(Input::Position, &[[1., 2., 3., 4.], [0.; 4]]);
    for times in 1..=2 {
        assert_eq!(m.run(15)[0], [10., 11., 12., 13.]);
        assert_eq!(m.spared(), times * (90 * 1000 + 95));
    }
    m.set_lanes(Input::Position, &[[200.; 4], [0.; 4]]);
    m.run(15);
    assert_eq!(m.spared(), 2 * 95 + 3 * 90 * 1000);
}

#[test]
fn floor_fract_and_mod_have_the_bits_of_the_standard_functions() {
    let two = || Expr::Swizzle(Box::new(Expr::Input(Input::Position)), vec![1]);
    let call = |k, args| Expr::Intrinsic(k, args);
    let body = vec![Stmt::Result(Some(Expr::Construct(
        Type::FLOAT4,
        vec![
            call(Intrinsic::Floor, vec![x()]),
            call(Intrinsic::Fract, vec![x()]),
            call(Intrinsic::Mod, vec![x(), two()]),
            Expr::Float(1.),
        ],
    )))];
    let mut m = Machine::<16>::new(&program(vec![], body)).unwrap();
    let edges = [0., 0.5, 1., 1.5, 2.5, 8388607.5, 8388608., 8388609., 1e30, f32::INFINITY, f32::MIN_POSITIVE, 1e-45];
    let near = edges.iter().flat_map(|x: &f32| [x.to_bits().saturating_sub(1), x.to_bits(), x.to_bits() + 1]);
    let bits: Vec<u32> = near.chain((0..1 << 31).step_by(65_521)).flat_map(|x| [x, x | 1 << 31]).collect();
    for group in bits.chunks(16) {
        let a: [f32; 16] = std::array::from_fn(|i| f32::from_bits(group[i % group.len()]));
        let b = a.map(|x| x * 0.3 + 1.);
        m.set_lanes(Input::Position, &[a, b]);
        for mask in [0xffff, 0x7ffe] {
            let found = m.run(mask);
            for i in (0..16).filter(|i| mask & 1 << i != 0) {
                let (x, y) = (a[i], b[i]);
                let expected = [x.floor(), x - x.floor(), x - y * (x / y).floor()];
                for (found, expected) in found.iter().map(|v| v[i]).zip(expected) {
                    let is_same = found.to_bits() == expected.to_bits() || found.is_nan() && expected.is_nan();
                    assert!(is_same, "{x:e} {y:e}: {found:e} {expected:e}");
                }
            }
        }
    }
}
