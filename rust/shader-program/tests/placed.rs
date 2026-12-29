use loom_shader_program::*;

fn machine(kind: Kind, expr: Expr) -> Machine<8> {
    Machine::new(&Program {
        kind,
        globals: vec![],
        global_values: vec![],
        functions: vec![Function {
            parameters: 0,
            locals: vec![],
            returns: kind.returns(),
            body: vec![Stmt::Result(Some(expr))],
        }],
    })
    .unwrap()
}

fn placer() -> Machine<8> {
    machine(
        Kind::Place,
        Expr::Construct(Type::matrix(4), (0..4).map(|i| Expr::Argument(Box::new(Expr::Int(i)))).collect()),
    )
}

#[test]
fn clipping_limits_and_state_restoration() {
    assert!(Coverage::<8>::new(16385, 1, [1.; 2]).is_none());
    assert!(Coverage::<8>::new(1, 1, [f32::from_bits(1), 1.]).is_none());
    assert!(Coverage::<8>::new(1, 1, [f32::INFINITY, 1.]).is_none());
    assert!(PlacedLayer::new(0, 1).is_none());
    assert!(PlacedLayer::new(1, 16385).is_none());
    let mut p = placer();
    p.set_argument(0, [7., 9., 3., 0.1]);
    let saved = p.place().unwrap();
    let mut coverage = Coverage::new(128, 64, [128., 64.]).unwrap();
    let mut args = [[0.; 4]; 8];
    args[0] = [-24., 32., 64., 0.];
    args[3][0] = 1.;
    assert!(!coverage.add(&mut p, 1, 0., &args[..7]));
    assert!(!coverage.add(&mut p, usize::MAX, 0., &args));
    assert!(coverage.add(&mut p, 2, 0., &args));
    assert!(!coverage.add(&mut p, 1, 0., &args));
    assert_eq!(p.place().unwrap(), saved);
    args[0][0] = -24.5;
    let mut coverage = Coverage::new(128, 64, [128., 64.]).unwrap();
    assert!(coverage.add(&mut p, 2, 0., &args));
    assert!(!coverage.add(&mut p, 1, 0., &args));
    assert_eq!(p.place().unwrap(), saved);
    args[0][0] = -300.;
    let mut coverage = Coverage::new(128, 64, [128., 64.]).unwrap();
    assert!(coverage.add(&mut p, 512, 0., &args));
    assert!(!coverage.add(&mut p, 1, 0., &args));
    assert_eq!(p.place().unwrap(), saved);
}

#[test]
fn clipped_tile_and_blend_order() {
    let mut layer = PlacedLayer::new(65, 33).unwrap();
    let mut p = placer();
    let mut f = machine(Kind::Instance, Expr::Input(Input::InstanceArgs));
    let mut arguments = [[0.; 4]; 8];
    arguments[0] = [64.5, 32.5, 1., 0.];
    arguments[3][0] = 1.;
    for color in [[0.; 4], [0.5, 0., 0., 0.5], [0., 0., 0.5, 0.5]] {
        arguments[1] = color;
        let batch = Placement { width: 65, height: 33, size: [65., 33.], time: 0., arguments: &arguments, count: 1 };
        batch.draw(&mut f, &mut p, Target::Layer(&mut layer), &mut |_, _, _| [0.; 4]);
        assert_eq!(layer.allocated_pixels(), usize::from(color != [0.; 4]));
    }
    let mut seen = vec![];
    layer.for_each_pixel(|at, pixel| seen.push((at, pixel)));
    assert_eq!(seen, [(2144, [0.25, 0., 0.5, 0.75])]);
}

#[test]
fn quad_requires_complete_finite_record() {
    let mut packed = [1.; 40];
    packed[24] = 2.;
    assert_eq!(Quad::unpack(&packed, 1).unwrap().size, [2., 2.]);
    assert!(Quad::unpack(&packed, usize::MAX).is_none());
    assert!(Quad::unpack(&packed[..39], 1).is_none());
    packed[39] = f32::NAN;
    assert!(Quad::unpack(&packed, 1).is_none());
}

#[test]
fn layer_budget_charges_the_whole_tile_only_once() {
    let mut p = placer();
    let mut f = machine(Kind::Instance, Expr::Input(Input::InstanceArgs));
    let mut layer = PlacedLayer::new(65, 33).unwrap();
    let mut arguments = [[0.; 4]; 8];
    arguments[0] = [64.5, 32.5, 1., 0.];
    arguments[1] = [1.; 4];
    arguments[3][0] = 1.;
    let mut c = Coverage::for_draw(65, 33, [65., 33.], 100).unwrap();
    assert!(c.limit_layer(&layer, 1));
    assert!(c.add(&mut p, 2, 0., &arguments));
    let job = Placement { width: 65, height: 33, size: [65., 33.], time: 0., arguments: &arguments, count: 1 };
    job.draw(&mut f, &mut p, Target::Layer(&mut layer), &mut |_, _, _| [0.; 4]);
    assert_eq!(layer.allocated_pixels(), 1);
    let mut next = Coverage::for_draw(65, 33, [65., 33.], 100).unwrap();
    assert!(next.limit_layer(&layer, 1024));
    assert!(next.add(&mut p, 1, 0., &arguments));
    arguments[0] = [12.5, 12.5, 1., 0.];
    assert!(!next.add(&mut p, 1, 0., &arguments));
    assert_eq!(layer.allocated_pixels(), 1);
}

#[test]
fn a_group_of_places_and_the_edges_of_its_pictures_are_the_same_as_one_by_one() {
    let at = |i| Expr::Swizzle(Box::new(Expr::Local(0)), vec![i]);
    let op = |k, a, b| Expr::Binary(k, Box::new(a), Box::new(b));
    let index = || Expr::Input(Input::InstanceIndex);
    let wave = |scale: f32| Expr::Intrinsic(Intrinsic::Sin, vec![op(Binary::Multiply, index(), Expr::Float(scale))]);
    let spot = |scale| op(Binary::Add, Expr::Float(20.), op(Binary::Multiply, wave(scale), Expr::Float(19.)));
    let column = |items: Vec<Expr>| Expr::Construct(Type::FLOAT4, items);
    let place = |opacity: f32| {
        Stmt::Result(Some(Expr::Construct(
            Type::matrix(4),
            vec![
                column(vec![spot(1.7), spot(2.3), op(Binary::Add, Expr::Float(5.), wave(0.9)), index()]),
                column(vec![Expr::Float(0.5), wave(3.1), wave(0.4), Expr::Float(0.7)]),
                column(vec![Expr::Float(1.); 4]),
                column(vec![Expr::Float(opacity), Expr::Float(0.), Expr::Float(0.), Expr::Float(0.)]),
            ],
        )))
    };
    let is_late = op(Binary::Greater, wave(1.1), Expr::Float(0.2));
    let program = |kind: Kind, locals, body| Program {
        kind,
        globals: vec![],
        global_values: vec![],
        functions: vec![Function { parameters: 0, locals, returns: kind.returns(), body }],
    };
    let placer = program(Kind::Place, vec![], vec![Stmt::Branch(is_late, vec![place(0.)], vec![place(0.8)])]);
    let slope = Expr::Intrinsic(Intrinsic::Fwidth, vec![at(0)]);
    let edge = Expr::Intrinsic(Intrinsic::Max, vec![slope, op(Binary::Multiply, at(0), at(1))]);
    let color = column(vec![edge, at(0), at(1), Expr::Float(0.6)]);
    let fragment = program(
        Kind::Instance,
        vec![Type::vector(Scalar::Float, 2)],
        vec![Stmt::Assign(0, vec![], Expr::Input(Input::InstanceUv)), Stmt::Result(Some(color))],
    );
    fn drawn<const N: usize>(fragment: &Program, placer: &Program, count: usize) -> Vec<[f32; 4]> {
        let mut pixels = vec![[0.; 4]; 41 * 40];
        let (mut fragment, mut placer) = (Machine::<N>::new(fragment).unwrap(), Machine::<N>::new(placer).unwrap());
        let batch = Placement { width: 41, height: 40, size: [41., 40.], time: 0., arguments: &[], count };
        batch.draw(&mut fragment, &mut placer, Target::Dense(&mut pixels), &mut |_, _, _| [0.; 4]);
        pixels
    }
    let mut before = 0;
    for count in [1, 7, 8, 9, 21] {
        let alone = drawn::<1>(&fragment, &placer, count);
        let shown = alone.iter().filter(|pixel| pixel[3] > 0.).count();
        assert!(shown >= before && shown > 0, "{count} places show {shown} pixels");
        before = shown;
        assert_eq!(drawn::<8>(&fragment, &placer, count), alone, "{count} places");
    }
    assert!(before > 200);
}

#[test]
fn minified_particle_lists_keep_a_sample_without_moving_clipped_or_empty_quads_into_view() {
    let mut fragment = machine(Kind::Instance, Expr::Input(Input::InstanceArgs));
    let batch = Placement { width: 20, height: 12, size: [400., 250.], time: 0., arguments: &[], count: 1 };
    let mut record = [0.; 20];
    record[..7].copy_from_slice(&[5., 5., 4., 4., 1., 0., 1.]);
    record[12..16].copy_from_slice(&[1., 0., 0., 1.]);
    for (x, width, expected) in [(5., 4., 1), (-1., 4., 0), (5., 0., 0), (395., 4., 1)] {
        record[0] = x;
        record[2] = width;
        let mut pixels = vec![[0.; 4]; batch.width * batch.height];
        assert!(batch.records(&mut fragment, &record, &mut pixels, &mut |_, _, _| [0.; 4]));
        assert_eq!(pixels.iter().filter(|p| p[0] == 1.).count(), expected);
    }
}
