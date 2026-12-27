use loom_shader_program::{Detail, Input, Kind, Machine, Program};
use std::io::{self, BufRead, BufWriter, Write};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut out = BufWriter::new(io::stdout().lock());
    let args: Vec<_> = std::env::args().collect();
    let mut sprites = vec![];
    let decode = if args.iter().any(|s| s == "--bundled") { Program::decode_bundled } else { Program::decode };
    for line in io::stdin().lock().lines() {
        let line = line?;
        let mut bytes = Vec::with_capacity(line.len() / 2);
        for pair in line.as_bytes().as_chunks::<2>().0 {
            bytes.push(u8::from_str_radix(std::str::from_utf8(pair)?, 16)?)
        }
        match decode(&bytes) {
            Ok(mut p) if args.get(1).is_some_and(|s| s == "memory") => {
                restore_literals(&mut p);
                for data in [p.encode()?, p.metal_source("s")?.into_bytes(), p.wgsl_source()?.into_bytes()] {
                    for byte in data {
                        write!(out, "{byte:02x}")?
                    }
                    write!(out, " ")?;
                }
                writeln!(out, "{}", cpu(&p, 12)?)?;
            }
            Ok(p) if args.get(1).is_some_and(|s| s == "placed") => sprites.push(p),
            Err(e) => writeln!(out, "!{e}")?,
            Ok(p) if args.get(1).is_some_and(|s| s == "gpu") => {
                for (i, text) in [p.metal_source("s")?, p.wgsl_source()?].iter().enumerate() {
                    if i > 0 {
                        write!(out, " ")?
                    }
                    for byte in text.bytes() {
                        write!(out, "{byte:02x}")?
                    }
                }
                writeln!(out)?;
            }
            Ok(p) if args.get(1).is_some_and(|s| s == "cpu") => {
                let rounds = args.get(2).ok_or("rounds")?.parse()?;
                match cpu(&p, rounds) {
                    Ok(line) => writeln!(out, "{line}")?,
                    Err(e) => writeln!(out, "!{e}")?,
                }
            }
            Ok(p) => {
                write!(out, "{} ", p.work()?.to_bits())?;
                for byte in p.encode()? {
                    write!(out, "{byte:02x}")?
                }
                writeln!(out)?;
            }
        }
    }
    if sprites.len() == 3 {
        placed(&sprites, &mut out)?;
    }
    Ok(())
}

fn cpu(p: &Program, rounds: usize) -> Result<String, String> {
    use std::fmt::Write;
    let mut machine = Machine::<8>::new(p)?;
    let mut result = machine.cost().to_bits().to_string();
    let mut state = 0x79120acu32;
    let edge = [
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        0.,
        -0.,
        0.5,
        -0.5,
        1.5,
        -2.5,
        3e9,
        -3e9,
        f32::from_bits(71362),
        4294967296.,
        7.,
        -7.,
        33.,
        f32::from_bits(1),
        -f32::from_bits(1),
        f32::MAX,
        -f32::MAX,
        -1.,
        1.,
        f32::MIN_POSITIVE,
        f32::from_bits(0xffc00012),
    ];
    let mut number = || {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        ((state as i32) >> 8) as f32 / 1048576.
    };
    let mut samples = 0u64;
    for j in 0..rounds {
        for &input in Input::ALL {
            let n = input.ty().components();
            let mut values = [0.; 9];
            for x in &mut values[..n] {
                *x = number()
            }
            machine.set(input, &values[..n]);
        }
        for i in 0..8 {
            machine.set_argument(i, std::array::from_fn(|_| number()))
        }
        if p.kind == Kind::Place {
            for v in machine.place().ok_or("place")? {
                let _ = write!(result, " {}", v.to_bits());
            }
            continue;
        }
        let mut x = [0.; 8];
        let mut y = [0.; 8];
        for i in 0..4 {
            if j < 4 {
                x[i] = number();
                y[i] = number();
            } else {
                let k = (j - 4) * 4 + i;
                x[i] = edge[k % edge.len()];
                y[i] = edge[k / edge.len() % edge.len()]
            }
        }
        for i in 0..4 {
            x[7 - i] = x[i];
            y[7 - i] = y[i];
        }
        machine.set_lanes(Input::Position, &[x, y]);
        machine.set_lanes(Input::Color, &[y, x, y.map(|v| 0. - v), x]);
        let mask: u32 = match j {
            1 => 5,
            2 => 10,
            _ => 15,
        };
        let lanes = mask | (mask.reverse_bits() >> 24);
        let v = machine.run_with(lanes, &mut |tex, uv, detail| {
            samples += 1;
            let level = if let Detail::Level(level) = detail { level } else { 0.25 };
            [uv[0], uv[1] * 0.5, level, tex as u8 as f32 + 1.]
        });
        for i in 0..4 {
            if mask & (1 << i) != 0 {
                for channel in v {
                    if channel[i].to_bits() != channel[7 - i].to_bits() {
                        return Err("lane order changed shader result".into());
                    }
                    let _ = write!(result, " {}", channel[i].to_bits());
                }
            }
        }
    }
    if !samples.is_multiple_of(2) {
        return Err("asymmetric sampler count".into());
    }
    let _ = write!(result, " {}", samples / 2);
    Ok(result)
}

fn placed(p: &[Program], out: &mut impl Write) -> Result<(), Box<dyn std::error::Error>> {
    use loom_shader_program::{Coverage, PlacedLayer, Placement, Target};
    let (width, height) = (67, 35);
    let size = [67., 35.];
    let mut placer = Machine::<8>::new(&p[0])?;
    let mut layer = PlacedLayer::new(width, height).ok_or("layer")?;
    let mut dense = vec![[0.; 4]; width * height];
    let mut coverage = Coverage::new(width, height, size).ok_or("coverage")?;
    let cases = [
        (1, 1, [[65., 34., 4., 0.], [1., 0., 0., 1.], [0., 0., 0., 1.]]),
        (2, 4, [[31., 31., 26., 0.7], [0.75, 0.25, 2., 0.6], [4., -7., 0.15, 1.]]),
        (1, 3, [[66.2, 34., 17., 0.3], [3., 0.75, -0.5, 1.5], [-2., -1., 0.2, 2.]]),
        (2, 2, [[-2., 4., 17., -0.4], [0.25, 0.125, 0.75, -0.5], [5., 1., 0.2, 1.]]),
        (1, 1, [[33., 17., 100., 0.], [0.125, -0.25, 0.5, 0.25], [0., 0., 0., 1.]]),
    ];
    for (which, count, args) in cases {
        let mut f = Machine::<8>::new(&p[which])?;
        let mut full = [[0.; 4]; 8];
        full[..3].copy_from_slice(&args);
        let ok = coverage.add(&mut placer, count, 0.25, &full);
        let batch = Placement { width, height, size, time: 0.25, count, arguments: &args };
        batch.draw(&mut f, &mut placer, Target::Dense(&mut dense), &mut |_, _, _| [0.; 4]);
        batch.draw(&mut f, &mut placer, Target::Layer(&mut layer), &mut |_, _, _| [0.; 4]);
        writeln!(out, "{ok} {}", layer.allocated_pixels())?;
        let mut sparse = vec![];
        layer.for_each_pixel(|i, p| sparse.push((i, p)));
        for (i, p) in sparse.into_iter().chain(dense.iter().copied().enumerate()) {
            let [r, g, b, a] = p.map(f32::to_bits);
            writeln!(out, "{i} {r} {g} {b} {a}")?;
        }
    }
    Ok(())
}

fn restore_literals(p: &mut Program) {
    use loom_shader_program::{Expr, PathStep, Stmt};
    fn expr(e: &mut Expr) {
        use Expr::*;
        match e {
            Float(x) => match x.to_bits() {
                0x7f100001 => *x = f32::NAN,
                0x7f100002 => *x = f32::INFINITY,
                0x7f100003 => *x = f32::NEG_INFINITY,
                _ => {}
            },
            Argument(a) | Unary(_, a) | Convert(_, a) | Swizzle(a, _) => expr(a),
            Index(a, b) | Binary(_, a, b) => {
                expr(a);
                expr(b)
            }
            Select(a, b, c) => {
                expr(a);
                expr(b);
                expr(c)
            }
            Call(_, args) | Construct(_, args) | Intrinsic(_, args) => args.iter_mut().for_each(expr),
            Sample(_, uv, lod) => {
                expr(uv);
                if let Some(l) = lod {
                    expr(l)
                }
            }
            _ => {}
        }
    }
    fn block(stmts: &mut [Stmt]) {
        for s in stmts {
            match s {
                Stmt::Assign(_, path, e) => {
                    expr(e);
                    for step in path {
                        if let PathStep::Index(i) = step {
                            expr(i)
                        }
                    }
                }
                Stmt::Branch(c, a, b) => {
                    expr(c);
                    block(a);
                    block(b)
                }
                Stmt::Loop { body, .. } => block(body),
                Stmt::Result(Some(e)) => expr(e),
                _ => {}
            }
        }
    }
    p.global_values.iter_mut().flatten().for_each(expr);
    for f in &mut p.functions {
        block(&mut f.body)
    }
}
