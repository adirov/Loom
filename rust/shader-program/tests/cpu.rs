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
