use super::{Kind, Machine, Programs, pictures::{FillPicture, FillPictures, sample, sample_rgba}};
use loom_runtime::{
    display::{SceneShader, ShaderInstance},
    identity::InstanceId,
    session::Session,
};
use loom_shader_program::{
    Binary, Detail, Expr, Image, Input, Intrinsic, PathStep, Placement, Program, Quad, Scalar, Stmt, Type,
};
use std::{collections::HashMap, sync::Arc};

#[derive(Clone, Debug, PartialEq)]
pub struct AtlasCell {
    pub uv: [f32; 4],
    pub size: [f32; 2],
    pub offset: [f32; 2],
}

#[derive(Clone)]
pub struct GlyphAtlas {
    pub width: usize,
    pub height: usize,
    pub alpha: Arc<[u8]>,
    pub by_glyph: HashMap<Arc<str>, AtlasCell>,
    pub ordered: Vec<AtlasCell>,
}

impl GlyphAtlas {
    fn cell(&self, index: usize, glyph: Option<&str>) -> Option<&AtlasCell> {
        if let Some(glyph) = glyph {
            self.by_glyph.get(glyph)
        } else {
            self.ordered.get(index)
        }
    }

    fn sample(&self, uv: [f32; 2]) -> [f32; 4] {
        if !uv[0].is_finite() || !uv[1].is_finite() || self.width == 0 || self.height == 0 {
            return [0.; 4];
        }
        let x = uv[0].clamp(0., 1.) * self.width as f32;
        let y = uv[1].clamp(0., 1.) * self.height as f32;
        let i = if x < 0.5 { -1_i32 } else { (x - 0.5) as i32 };
        let j = if y < 0.5 { -1_i32 } else { (y - 0.5) as i32 };
        let fx = x - 0.5 - i as f32;
        let fy = y - 0.5 - j as f32;
        let left = i.max(0) as usize;
        let right = (i + 1).min(self.width as i32 - 1) as usize;
        let top = j.max(0) as usize * self.width;
        let bottom = (j + 1).min(self.height as i32 - 1) as usize * self.width;
        let texel = |idx: usize| self.alpha[idx] as f32 / 255.;
        let a = texel(top + left) * (1. - fx) + texel(top + right) * fx;
        let b = texel(bottom + left) * (1. - fx) + texel(bottom + right) * fx;
        let v = a * (1. - fy) + b * fy;
        [v; 4]
    }
}

struct Coster<'a> {
    program: &'a Program,
    globals: Vec<bool>,
    functions: Vec<u64>,
    locals: &'a [Type],
    returns: Type,
}

impl<'a> Coster<'a> {
    fn cost(program: &'a Program) -> u64 {
        let mut me = Self {
            program,
            globals: Vec::with_capacity(program.globals.len()),
            functions: Vec::with_capacity(program.functions.len()),
            locals: &[],
            returns: Type::FLOAT4,
        };
        for (&ty, values) in program.globals.iter().zip(&program.global_values) {
            let mut steady = true;
            for value in values {
                let (_, s, _) = me.expr(value);
                steady &= s;
            }
            let _ = ty;
            me.globals.push(steady);
        }
        for f in &program.functions {
            me.locals = &f.locals;
            me.returns = f.returns;
            let mut cost = 1u64;
            for local in &f.locals[f.parameters..] {
                cost = cost.saturating_add(local.components() as u64);
            }
            cost = cost.saturating_add(f.returns.components() as u64);
            cost = cost.saturating_add(me.block(&f.body));
            me.functions.push(cost);
        }
        me.functions.last().copied().unwrap_or(1)
    }

    fn binary_result(op: Binary, a: Type, b: Type) -> Type {
        match op {
            Binary::Less | Binary::LessEqual | Binary::Greater | Binary::GreaterEqual | Binary::Equal | Binary::NotEqual | Binary::And | Binary::Or => Type::BOOL,
            Binary::Multiply if a.is_matrix() && b.is_matrix() => Type { columns: b.columns, ..a },
            Binary::Multiply if a.is_matrix() && !b.is_scalar() => Type { columns: 1, ..a },
            Binary::Multiply if b.is_matrix() && !a.is_scalar() => Type { size: b.columns, columns: 1, ..b },
            _ if a.components() >= b.components() => a,
            _ => b,
        }
    }

    fn block(&self, body: &[Stmt]) -> u64 {
        let mut cost = 0u64;
        for stmt in body {
            cost = cost.saturating_add(self.stmt(stmt));
        }
        cost
    }

    fn stmt(&self, stmt: &Stmt) -> u64 {
        match stmt {
            Stmt::Assign(slot, path, value) => {
                let mut ty = self.locals.get(*slot).copied().unwrap_or(Type::FLOAT);
                let mut cost = 0u64;
                let mut moving = false;
                let mut lanes: Option<&[u8]> = None;
                for step in path {
                    match step {
                        PathStep::Swizzle(parts) => lanes = Some(parts),
                        PathStep::Index(idx) => {
                            ty = ty.element();
                            if !matches!(idx, Expr::Int(_) | Expr::Uint(_)) {
                                let (c, _, _) = self.expr(idx);
                                cost = cost.saturating_add(c).saturating_add(1);
                                if moving {
                                    cost = cost.saturating_add(1);
                                }
                                moving = true;
                            }
                        }
                    }
                }
                let (vc, _, vty) = self.expr(value);
                cost = cost.saturating_add(vc);
                let op_cost = if moving { 4u64 } else { 1u64 };
                let is_run = lanes.is_none_or(|l| l.windows(2).all(|w| w[0] + 1 == w[1]));
                if is_run {
                    cost = cost.saturating_add(op_cost * vty.components() as u64);
                } else {
                    cost = cost.saturating_add(op_cost * lanes.map_or(0, |l| l.len()) as u64);
                }
                cost
            }
            Stmt::Branch(cond, yes, no) => {
                let (c, _, _) = self.expr(cond);
                c.saturating_add(1)
                    .saturating_add(self.block(yes))
                    .saturating_add(1)
                    .saturating_add(self.block(no))
            }
            Stmt::Loop { count, body, .. } => {
                let once = 1u64.saturating_add(self.block(body));
                once.saturating_mul(*count as u64)
            }
            Stmt::Result(value) => {
                let mut cost = 0u64;
                if let Some(v) = value {
                    let (c, _, vt) = self.expr(v);
                    cost = cost.saturating_add(c).saturating_add(vt.components() as u64);
                }
                cost
            }
            Stmt::Exit | Stmt::Skip => 0,
        }
    }

    fn expr(&self, expr: &Expr) -> (u64, bool, Type) {
        let emit = |op_cost: u64, count: usize, steady: bool| -> u64 {
            if steady { 0 } else { op_cost.saturating_mul(count as u64) }
        };
        match expr {
            Expr::Float(_) => (0, true, Type::FLOAT),
            Expr::Int(_) => (0, true, Type::INT),
            Expr::Uint(_) => (0, true, Type::UINT),
            Expr::Bool(_) => (0, true, Type::BOOL),
            Expr::Local(slot) => (0, false, self.locals.get(*slot).copied().unwrap_or(Type::FLOAT)),
            Expr::Global(i) => (
                0,
                self.globals.get(*i).copied().unwrap_or(false),
                self.program.globals.get(*i).copied().unwrap_or(Type::FLOAT),
            ),
            Expr::Input(i) => (0, !matches!(i, Input::Position | Input::Color), i.ty()),
            Expr::Argument(idx) => {
                if matches!(idx.as_ref(), Expr::Int(_) | Expr::Uint(_)) {
                    (0, true, Type::FLOAT4)
                } else {
                    let (c, _, _) = self.expr(idx);
                    (c.saturating_add(1).saturating_add(4 * 4), false, Type::FLOAT4)
                }
            }
            Expr::Unary(_, a) => {
                let (c, s, ty) = self.expr(a);
                (c.saturating_add(emit(1, ty.components(), s)), s, ty)
            }
            Expr::Binary(op, a, b) => {
                let (ca, sa, ta) = self.expr(a);
                let (cb, sb, tb) = self.expr(b);
                let s = sa && sb;
                let res = Self::binary_result(*op, ta, tb);
                let mut cost = ca.saturating_add(cb);
                if *op == Binary::Multiply && (ta.is_matrix() || tb.is_matrix()) && !ta.is_scalar() && !tb.is_scalar() {
                    if !ta.is_matrix() {
                        cost = cost.saturating_add(emit(1, ta.components() * tb.columns as usize + tb.columns as usize, s));
                    } else {
                        let cols = if tb.is_matrix() { tb.columns as usize } else { 1 };
                        let k = ta.columns as usize;
                        let sz = ta.size as usize;
                        let per_col = k * sz + k.saturating_sub(1) * sz;
                        let join = if tb.is_matrix() { res.components() } else { 0 };
                        cost = cost.saturating_add(emit(1, cols * per_col + join, s));
                    }
                    return (cost, s, res);
                }
                let op_cost = match op {
                    Binary::Divide | Binary::Remainder if ta.scalar != Scalar::Float => 4,
                    _ => 1,
                };
                (cost.saturating_add(emit(op_cost, res.components(), s)), s, res)
            }
            Expr::Select(c, a, b) => {
                let (cc, sc, _) = self.expr(c);
                let (ca, sa, ta) = self.expr(a);
                let (cb, sb, _) = self.expr(b);
                let s = sc && sa && sb;
                (cc.saturating_add(ca).saturating_add(cb).saturating_add(emit(1, ta.components(), s)), s, ta)
            }
            Expr::Call(i, args) => {
                let mut cost = 0u64;
                for arg in args {
                    let (c, _, ty) = self.expr(arg);
                    cost = cost.saturating_add(c).saturating_add(ty.components() as u64);
                }
                let fn_cost = self.functions.get(*i).copied().unwrap_or(0);
                let ret = self.program.functions.get(*i).map_or(Type::FLOAT, |f| f.returns);
                cost = cost.saturating_add(fn_cost).saturating_add(ret.components() as u64);
                (cost, false, ret)
            }
            Expr::Convert(scalar, a) => {
                let (c, s, ta) = self.expr(a);
                let res = Type { scalar: *scalar, ..ta };
                let converts = matches!(
                    (ta.scalar, scalar),
                    (Scalar::Float, Scalar::Int | Scalar::Uint)
                        | (Scalar::Int | Scalar::Uint, Scalar::Float)
                        | (Scalar::Bool, Scalar::Int | Scalar::Uint)
                );
                let extra = if converts { emit(1, res.components(), s) } else { 0 };
                (c.saturating_add(extra), s, res)
            }
            Expr::Swizzle(a, lanes) => {
                let (c, s, ta) = self.expr(a);
                let res = Type { size: lanes.len() as u8, columns: 1, count: 0, ..ta };
                let is_run = lanes.windows(2).all(|w| w[0] + 1 == w[1]);
                let extra = if is_run { 0 } else { emit(1, lanes.len(), s) };
                (c.saturating_add(extra), s, res)
            }
            Expr::Construct(ty, args) => {
                let mut cost = 0u64;
                let mut steady = true;
                let mut total_w = 0usize;
                for arg in args {
                    let (c, s, aty) = self.expr(arg);
                    cost = cost.saturating_add(c);
                    steady &= s;
                    total_w += aty.components();
                }
                let extra = if args.len() == 1 {
                    if total_w == ty.components() {
                        0
                    } else {
                        emit(1, ty.components(), steady)
                    }
                } else {
                    emit(1, total_w, steady)
                };
                (cost.saturating_add(extra), steady, *ty)
            }
            Expr::Index(whole, idx) => {
                let (cw, sw, tw) = self.expr(whole);
                let elem = tw.element();
                if matches!(idx.as_ref(), Expr::Int(_) | Expr::Uint(_)) {
                    (cw, sw, elem)
                } else {
                    let (ci, _, _) = self.expr(idx);
                    (cw.saturating_add(ci).saturating_add(1).saturating_add(4 * elem.components() as u64), false, elem)
                }
            }
            Expr::Sample(_, uv, lod) => {
                let (cu, _, _) = self.expr(uv);
                let cl = lod.as_deref().map_or(0, |e| self.expr(e).0);
                (cu.saturating_add(cl).saturating_add(24 * 4), false, Type::FLOAT4)
            }
            Expr::Intrinsic(k, args) => {
                let mut cost = 0u64;
                let mut steady = true;
                let mut last = true;
                let mut ts = Vec::with_capacity(args.len());
                for arg in args {
                    let (c, s, aty) = self.expr(arg);
                    cost = cost.saturating_add(c);
                    steady &= s;
                    last = s;
                    ts.push(aty);
                }
                let res = k.result(&ts).unwrap_or(Type::FLOAT);
                let w = res.components();
                let aw = ts.first().map_or(1, |t| t.components());
                let extra = match k {
                    Intrinsic::Exp
                    | Intrinsic::Exp2
                    | Intrinsic::Log
                    | Intrinsic::Log2
                    | Intrinsic::Sin
                    | Intrinsic::Cos
                    | Intrinsic::Tan
                    | Intrinsic::Asin
                    | Intrinsic::Acos
                    | Intrinsic::Atan
                    | Intrinsic::Sinh
                    | Intrinsic::Cosh
                    | Intrinsic::Tanh
                    | Intrinsic::Pow
                    | Intrinsic::Atan2 => emit(16, w, steady),
                    Intrinsic::Abs if ts[0].scalar == Scalar::Uint => 0,
                    Intrinsic::Clamp if ts[0].scalar != Scalar::Float => emit(1, 2 * w, steady),
                    Intrinsic::Fract | Intrinsic::Rsqrt | Intrinsic::Step => emit(1, 2 * w, steady),
                    Intrinsic::Fwidth => emit(1, 5 * w, steady),
                    Intrinsic::Fmod | Intrinsic::Mod => emit(1, 4 * w, steady),
                    Intrinsic::Dot => emit(1, aw, steady),
                    Intrinsic::Length => emit(1, aw + 1, steady),
                    Intrinsic::Distance => emit(1, 2 * aw + 1, steady),
                    Intrinsic::Normalize => emit(1, 2 * aw + 2, steady),
                    Intrinsic::Cross => emit(1, 12, steady),
                    Intrinsic::Reflect => emit(1, 3 * aw + 1, steady),
                    Intrinsic::Faceforward => emit(1, 2 * aw + 2, steady),
                    Intrinsic::Refract => emit(1, 5 * aw + 9 - usize::from(last), steady),
                    Intrinsic::Determinant => {
                        let ops = match ts[0].size {
                            2 => 3,
                            3 => 14,
                            4 => 63,
                            _ => 1,
                        };
                        emit(1, ops, steady)
                    }
                    _ => emit(1, w, steady),
                };
                (cost.saturating_add(extra), steady, res)
            }
        }
    }
}

struct Kept {
    shader: SceneShader,
    pictures: FillPictures,
    size: [f64; 2],
    image: FillImage,
    shown: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct SourceKey {
    document: usize,
    nodes: usize,
    node_count: usize,
    instructions: usize,
    instruction_count: usize,
    meta: Option<loom_runtime::model::Value>,
}

impl SourceKey {
    fn of(session: &Session<'_>) -> Self {
        let doc = session.document();
        Self {
            document: std::ptr::from_ref(doc) as usize,
            nodes: doc.tree.nodes.as_ptr() as usize,
            node_count: doc.tree.nodes.len(),
            instructions: doc.program.instructions.as_ptr() as usize,
            instruction_count: doc.program.instructions.len(),
            meta: doc.meta,
        }
    }
}

struct CompiledFill {
    cost: u64,
    machine: Arc<Machine<16>>,
}

struct CompiledInstance {
    work: f64,
    machine: Arc<Machine<16>>,
}

#[derive(Default)]
pub struct DocumentFills {
    source: Option<SourceKey>,
    programs: Programs,
    compiled_fills: HashMap<String, CompiledFill>,
    compiled_instances: HashMap<String, CompiledInstance>,
    kept: HashMap<InstanceId, Kept>,
    remaining: usize,
    spent: f64,
    recorded: f64,
}

#[derive(Clone)]
pub struct FillImage {
    pub width: usize,
    pub height: usize,
    pub pixels: Arc<[u8]>,
}

fn dimensions(size: [f64; 2], scale: f64, cost: f64, work: f64) -> Option<[usize; 2]> {
    let [w, h] = size.map(|n| n * scale);
    if ![w, h, cost].iter().all(|v| v.is_finite() && *v > 0.) || cost > 2e7 {
        return None;
    }
    let fit = (1024. / w.max(h).max(1.))
        .min((work / (cost * (size[0] * size[1] * scale * scale)).max(1.)).sqrt())
        .min(1.);
    let sides = [w, h].map(|n| (n * fit).round().clamp(1., 1024.) as usize);
    ((sides[0].div_ceil(8) * sides[1].div_ceil(2)) as f64 * cost * 16. <= 4e7).then_some(sides)
}

fn pack_instances(instances: &[ShaderInstance], atlas: Option<&GlyphAtlas>) -> (Vec<f32>, Vec<Quad>) {
    let mut packed = Vec::with_capacity(instances.len() * 20);
    let mut quads = Vec::with_capacity(instances.len());
    for (index, instance) in instances.iter().enumerate() {
        let v = instance.values;
        let (mut x, mut y, mut w, mut h) = (v[0], v[1], v[2], v[3]);
        let mut rect = [0.0_f32, 0.0, 1.0, 1.0];
        let mut box_rect = [0.0_f32; 4];
        let mut scale = v[4];
        let mut missing = false;
        if let Some(atlas) = atlas {
            if let Some(cell) = atlas.cell(instance.cell as usize, instance.glyph.as_deref()) {
                rect = cell.uv;
                box_rect = [
                    cell.offset[0] - cell.size[0] / 2.,
                    cell.offset[1] - cell.size[1] / 2.,
                    cell.size[0],
                    cell.size[1],
                ];
                if w == 0. && h == 0. {
                    w = cell.size[0];
                    h = cell.size[1];
                    x += cell.offset[0];
                    y += cell.offset[1];
                }
            } else {
                scale = 0.;
                missing = true;
            }
        }
        packed.extend_from_slice(&[
            x,
            y,
            w,
            h,
            scale,
            v[5] * std::f32::consts::PI / 180.,
            v[6].clamp(0., 1.),
            f32::from(instance.cell),
            rect[0],
            rect[1],
            rect[2],
            rect[3],
            v[7],
            v[8],
            v[9],
            v[10],
            box_rect[0],
            box_rect[1],
            box_rect[2],
            box_rect[3],
        ]);
        if !missing && let Some(quad) = Quad::unpack(&packed, index) {
            quads.push(quad);
        }
    }
    (packed, quads)
}

fn instance_pixels(quads: &[Quad], width: usize, height: usize, size: [f64; 2]) -> (f64, f64) {
    let scale = [width as f32 / size[0] as f32, height as f32 / size[1] as f32];
    let (mut boxes, mut covered) = (0., 0.);
    for quad in quads {
        let Some([xs, ys]) = quad.bounds(width, height, scale) else {
            continue;
        };
        let pixels = (xs.len() * ys.len()) as f64;
        let w = f64::from((quad.size[0] * scale[0]).abs());
        let h = f64::from((quad.size[1] * scale[1]).abs());
        boxes += pixels;
        covered += pixels.min(w * h + w + h + 1.);
    }
    (boxes, covered)
}

fn blend_premultiplied(src: [f32; 4], dst: &mut [f32; 4]) {
    if !src.iter().all(|v| v.is_finite()) {
        return;
    }
    let s = src.map(|v| v.clamp(0., 1.));
    let keep = 1. - s[3];
    for i in 0..4 {
        dst[i] = (s[i] + dst[i] * keep).clamp(0., 1.);
    }
}

fn sampled(
    shader: &SceneShader,
    pictures: &FillPictures,
    before: Option<&FillImage>,
    image: Image,
    uv: [f32; 2],
    detail: Detail,
) -> [f32; 4] {
    match image {
        Image::Input0 => sample(shader.textures[0].as_ref(), pictures.shown[0].as_ref(), uv, detail),
        Image::Input1 => sample(shader.textures[1].as_ref(), pictures.shown[1].as_ref(), uv, detail),
        _ => before.map_or([0.; 4], |img| sample_rgba(img.width, img.height, &img.pixels, uv)),
    }
}

impl DocumentFills {
    pub fn begin(&mut self, session: &Session<'_>) {
        let key = SourceKey::of(session);
        if self.source != Some(key) {
            self.programs
                .begin(session.values(), session.document().meta);
            self.compiled_fills.clear();
            self.compiled_instances.clear();
            self.source = Some(key);
        }
        self.kept.retain(|_, kept| std::mem::take(&mut kept.shown));
        self.spent = 0.;
        self.recorded = 0.;
        self.remaining = 4 * 1024 * 1024;
    }

    pub fn render(
        &mut self,
        session: &Session<'_>,
        shader: &SceneShader,
        size: [f64; 2],
        scale: f64,
    ) -> Option<FillImage> {
        self.render_with_pictures(session, None, shader, size, scale, None, &FillPictures::default())
    }

    fn compiled_fill(&mut self, session: &Session<'_>, name: &str) -> Option<(u64, Arc<Machine<16>>)> {
        if let Some(entry) = self.compiled_fills.get(name) {
            return Some((entry.cost, Arc::clone(&entry.machine)));
        }
        let program = self.programs.lookup(session.values(), name, Kind::Fill)?;
        let cost = Coster::cost(&program);
        let machine = Arc::new(Machine::with_slopes(&program).ok()?);
        self.compiled_fills.insert(
            name.to_owned(),
            CompiledFill {
                cost,
                machine: Arc::clone(&machine),
            },
        );
        Some((cost, machine))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_with_pictures(
        &mut self,
        session: &Session<'_>,
        element: Option<InstanceId>,
        shader: &SceneShader,
        size: [f64; 2],
        scale: f64,
        atlas: Option<&GlyphAtlas>,
        pictures: &FillPictures,
    ) -> Option<FillImage> {
        if let Some(instances) = shader.instances.as_deref() {
            return self.render_instances(session, shader, instances, size, scale, atlas, pictures);
        }
        if !shader.passes.is_empty() {
            return self.keep_chain(session, element, shader, size, scale, pictures);
        }
        let (cost, machine) = self.compiled_fill(session, &shader.name)?;
        self.keep(element, cost, shader, size, scale, pictures, || Some((*machine).clone()))
    }

    #[allow(clippy::too_many_arguments)]
    fn keep_chain(
        &mut self,
        session: &Session<'_>,
        element: Option<InstanceId>,
        shader: &SceneShader,
        size: [f64; 2],
        scale: f64,
        pictures: &FillPictures,
    ) -> Option<FillImage> {
        let (base_cost, base_machine) = self.compiled_fill(session, &shader.name)?;
        let mut steps = Vec::with_capacity(shader.passes.len());
        let mut total_cost = f64::from(base_cost as f32 / 16.);
        for pass in &shader.passes {
            let Some(name) = pass.name.as_deref() else {
                continue;
            };
            let (cost, machine) = self.compiled_fill(session, name)?;
            total_cost += f64::from(cost as f32 / 16.) * f64::from(pass.scale[0] * pass.scale[1]);
            steps.push((cost, machine, pass.arguments, pass.scale));
        }
        let is_moving = shader.moving || pictures.is_moving;
        let whole = self.sides((total_cost * 16.).round() as u64, is_moving, size, scale)?;
        let final_sides = steps.last().map_or(whole, |(_, _, _, pass_scale)| {
            [
                ((whole[0] as f64) * f64::from(pass_scale[0])).round().max(1.) as usize,
                ((whole[1] as f64) * f64::from(pass_scale[1])).round().max(1.) as usize,
            ]
        });
        if let Some(kept) = element.and_then(|element| self.kept.get_mut(&element))
            && kept.size == size
            && [kept.image.width, kept.image.height] == final_sides
            && kept.shader == *shader
            && kept.pictures.shown == pictures.shown
        {
            kept.shown = true;
            return Some(kept.image.clone());
        }
        let mut before = self.draw_step(
            (*base_machine).clone(),
            base_cost,
            &shader.arguments,
            shader,
            whole,
            size,
            pictures,
            None,
        )?;
        for (cost, machine, args, pass_scale) in steps {
            let across = ((whole[0] as f64) * f64::from(pass_scale[0])).round().max(1.) as usize;
            let down = ((whole[1] as f64) * f64::from(pass_scale[1])).round().max(1.) as usize;
            before = self.draw_step(
                (*machine).clone(),
                cost,
                &args,
                shader,
                [across, down],
                size,
                pictures,
                Some(&before),
            )?;
        }
        if let Some(element) = element {
            let kept = Kept {
                shader: shader.clone(),
                pictures: pictures.clone(),
                size,
                image: before.clone(),
                shown: true,
            };
            self.kept.insert(element, kept);
        }
        Some(before)
    }

    #[allow(clippy::too_many_arguments)]
    fn keep(
        &mut self,
        element: Option<InstanceId>,
        cost: u64,
        shader: &SceneShader,
        size: [f64; 2],
        scale: f64,
        pictures: &FillPictures,
        machine: impl FnOnce() -> Option<Machine<16>>,
    ) -> Option<FillImage> {
        let is_moving = shader.moving || pictures.is_moving;
        let sides = self.sides(cost, is_moving, size, scale)?;
        if let Some(kept) = element.and_then(|element| self.kept.get_mut(&element))
            && kept.size == size
            && [kept.image.width, kept.image.height] == sides
            && kept.shader == *shader
            && kept.pictures.shown == pictures.shown
        {
            kept.shown = true;
            return Some(kept.image.clone());
        }
        let image = self.draw(machine()?, cost, shader, size, scale, pictures)?;
        if let Some(element) = element {
            let kept = Kept { shader: shader.clone(), pictures: pictures.clone(), size, image: image.clone(), shown: true };
            self.kept.insert(element, kept);
        }
        Some(image)
    }

    pub fn effect(&mut self, session: &Session<'_>, name: &str) -> Option<(Vec<u32>, bool)> {
        let program = [Kind::Color, Kind::Distortion, Kind::Layer]
            .into_iter()
            .find_map(|kind| self.programs.lookup(session.values(), name, kind))?;
        Some((program.words().ok()?, program.kind != Kind::Color))
    }

    #[allow(clippy::too_many_arguments)]
    fn render_instances(
        &mut self,
        session: &Session<'_>,
        shader: &SceneShader,
        instances: &[ShaderInstance],
        size: [f64; 2],
        scale: f64,
        atlas: Option<&GlyphAtlas>,
        pictures: &FillPictures,
    ) -> Option<FillImage> {
        let is_moving = shader.moving || pictures.is_moving;
        if instances.is_empty()
            || !size.iter().all(|v| v.is_finite() && *v > 0.)
            || !scale.is_finite()
            || scale <= 0.
        {
            return None;
        }
        let compiled = if let Some(entry) = self.compiled_instances.get(shader.name.as_ref()) {
            Some(((*entry.machine).clone(), entry.work))
        } else if let Some(p) = self
            .programs
            .lookup(session.values(), &shader.name, Kind::Instance)
        {
            let m = Machine::<16>::new(&p).ok()?;
            if !m.cost().is_finite() {
                return None;
            }
            let work = m.cost().max(p.work().unwrap_or(1.));
            let machine = Arc::new(m);
            self.compiled_instances.insert(
                shader.name.as_ref().to_owned(),
                CompiledInstance {
                    work,
                    machine: Arc::clone(&machine),
                },
            );
            Some(((*machine).clone(), work))
        } else {
            None
        };
        if compiled.is_none() && (shader.name.as_ref() != "atlas" || atlas.is_none()) {
            return None;
        }
        const RECORD_SIDE: f64 = 512.;
        const GLYPH_SIDE: f64 = 1024.;
        const LEAST_SIDE: f64 = 96.;
        const RECORD_BUDGET: f64 = 4e6;
        const MOVING_BUDGET: f64 = 3e6;
        const BOX_WORK: f64 = 4.;
        const RECORD_WORK: f64 = 8.;
        const PIXEL_WORK: f64 = 12.;

        let max_side = size[0].max(size[1]);
        let whole = scale.min((if atlas.is_some() { GLYPH_SIDE } else { RECORD_SIDE }) / max_side);
        let least = LEAST_SIDE / max_side;
        let side = |length: f64, fit: f64| (length * fit).round().max(1.) as usize;
        let limit = if !is_moving {
            RECORD_BUDGET
        } else {
            MOVING_BUDGET.min((MOVING_BUDGET - self.recorded).max(MOVING_BUDGET / 16.))
        };
        let (machine, weight_extra) = match compiled {
            Some((m, work)) => (Some(m), work),
            None => (None, 0.),
        };
        let weight = PIXEL_WORK + weight_extra;
        let (packed, quads) = pack_instances(instances, atlas);
        let mut fit = whole;
        let (mut width, mut height) = (side(size[0], fit), side(size[1], fit));
        let cost = |w: usize, h: usize| -> f64 {
            let (boxes, covered) = instance_pixels(&quads, w, h, size);
            (w * h) as f64 + quads.len() as f64 * RECORD_WORK + boxes * BOX_WORK + covered * weight
        };
        let mut spending = cost(width, height);
        while spending > (if fit > least { limit } else { RECORD_BUDGET }) && (width > 1 || height > 1)
        {
            let next = fit * (limit / spending).sqrt().min(0.85);
            fit = if fit > least { next.max(least) } else { next };
            (width, height) = (side(size[0], fit), side(size[1], fit));
            spending = cost(width, height);
        }
        if spending > RECORD_BUDGET {
            return None;
        }
        self.remaining = self.remaining.checked_sub(width * height)?;
        if is_moving {
            self.recorded += spending;
        }
        let mut color = vec![[0_f32; 4]; width * height];
        let size32 = [size[0] as f32, size[1] as f32];
        if let Some(mut machine) = machine {
            if !quads.is_empty() {
                let mut sampler = |image: Image, uv: [f32; 2], detail: Detail| {
                    let level = match detail {
                        Detail::Step { .. } => Detail::Level(0.),
                        level => level,
                    };
                    match (image, atlas) {
                        (Image::Input0, Some(atlas)) => atlas.sample(uv),
                        _ => sampled(shader, pictures, None, image, uv, level),
                    }
                };
                let placement = Placement {
                    width,
                    height,
                    size: size32,
                    time: shader.seconds,
                    arguments: &shader.arguments,
                    count: instances.len(),
                };
                if !placement.records(&mut machine, &packed, &mut color, &mut sampler) {
                    return None;
                }
            }
        } else if let Some(atlas) = atlas {
            let ink = shader.arguments[0];
            let tint = [ink[0] * ink[3], ink[1] * ink[3], ink[2] * ink[3], ink[3]];
            let density = [width as f32 / size32[0], height as f32 / size32[1]];
            for quad in &quads {
                let Some([xs, ys]) = quad.bounds(width, height, density) else {
                    continue;
                };
                let (c, s) = (quad.angle.cos(), quad.angle.sin());
                for y in ys {
                    let py = (y as f32 + 0.5) / density[1];
                    let dy = py - quad.center[1];
                    for x in xs.clone() {
                        let px = (x as f32 + 0.5) / density[0];
                        let dx = px - quad.center[0];
                        let u = (dx * c + dy * s) / quad.size[0] + 0.5;
                        let v = (dy * c - dx * s) / quad.size[1] + 0.5;
                        if (0.0..1.0).contains(&u) && (0.0..1.0).contains(&v) {
                            let uv = [
                                quad.cell_rect[0] + u * quad.cell_rect[2],
                                quad.cell_rect[1] + v * quad.cell_rect[3],
                            ];
                            let texel = atlas.sample(uv);
                            let base = if tint[3] > 0. {
                                tint.map(|ch| ch * texel[3])
                            } else {
                                texel
                            };
                            blend_premultiplied(
                                base.map(|ch| ch * quad.opacity),
                                &mut color[y * width + x],
                            );
                        }
                    }
                }
            }
        }
        let byte = |v: f32| (v.clamp(0., 1.) * 255. + 0.5) as u8;
        let mut pixels = Vec::with_capacity(width * height * 4);
        for &[r, g, b, a] in &color {
            if r == 0. && g == 0. && b == 0. && a == 0. {
                pixels.extend([0, 0, 0, 0]);
            } else {
                let a = a.min(1.);
                pixels.extend([byte(r.min(a)), byte(g.min(a)), byte(b.min(a)), byte(a)]);
            }
        }
        Some(FillImage {
            width,
            height,
            pixels: pixels.into(),
        })
    }

    fn sides(&self, cost: u64, is_moving: bool, size: [f64; 2], scale: f64) -> Option<[usize; 2]> {
        let work = if is_moving {
            (2e6 - self.spent).max(2e6 / 32.)
        } else {
            2e7
        };
        dimensions(size, scale, f64::from(cost as f32 / 16.), work)
    }

    fn draw(
        &mut self,
        machine: Machine<16>,
        raw_cost: u64,
        shader: &SceneShader,
        size: [f64; 2],
        scale: f64,
        pictures: &FillPictures,
    ) -> Option<FillImage> {
        let is_moving = shader.moving || pictures.is_moving;
        let sides = self.sides(raw_cost, is_moving, size, scale)?;
        self.draw_step(machine, raw_cost, &shader.arguments, shader, sides, size, pictures, None)
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_step(
        &mut self,
        mut machine: Machine<16>,
        raw_cost: u64,
        arguments: &[[f32; 4]; 8],
        shader: &SceneShader,
        [width, height]: [usize; 2],
        size: [f64; 2],
        pictures: &FillPictures,
        before: Option<&FillImage>,
    ) -> Option<FillImage> {
        let is_moving = shader.moving || pictures.is_moving;
        if is_moving {
            self.spent += f64::from(raw_cost as f32 / 16.) * (width * height) as f64;
        }
        self.remaining = self.remaining.checked_sub(width * height)?;
        let size = size.map(|x| x as f32);
        let density = [width as f32 / size[0], height as f32 / size[1]];
        if density.iter().any(|d| !d.is_finite() || *d <= 0.) {
            return None;
        }
        machine.set(Input::Size, &size);
        machine.set(Input::Scale, &[density[0]]);
        machine.set(
            Input::TargetSize,
            &[(size[0] * density[0]).ceil(), (size[1] * density[1]).ceil()],
        );
        machine.set(Input::Time, &[shader.seconds]);
        for (i, &arg) in arguments.iter().enumerate() {
            machine.set_argument(i, arg);
        }
        let mut sampler = |image: Image, uv: [f32; 2], detail: Detail| sampled(shader, pictures, before, image, uv, detail);
        let is_reduced = pictures.shown.iter().flatten().any(FillPicture::is_reduced);
        let (across, down) = if machine.has_slopes() || is_reduced { (8, 2) } else { (16, 1) };
        let mut pixels = vec![0; width * height * 4];
        for top in (0..height).step_by(down) {
            for start in (0..width).step_by(across) {
                let column = |i: usize| start + i % across;
                let row = |i: usize| top + i / across;
                machine.set_lanes(
                    Input::Position,
                    &[
                        std::array::from_fn(|i| (column(i) as f32 + 0.5) / density[0]),
                        std::array::from_fn(|i| (row(i) as f32 + 0.5) / density[1]),
                    ],
                );
                let count = (width - start).min(across);
                let mask = if down == 1 { (1 << count) - 1 } else { u32::MAX };
                let lanes = machine.run_with(mask, &mut sampler);
                for i in (0..16).filter(|&i| column(i) < width && row(i) < height) {
                    let [r, g, b, a] = lanes.map(|v| (v[i].clamp(0., 1.) * 255.).round() as u8);
                    let at = (row(i) * width + column(i)) * 4;
                    pixels[at..at + 4].copy_from_slice(&[r.min(a), g.min(a), b.min(a), a]);
                }
            }
        }
        Some(FillImage {
            width,
            height,
            pixels: pixels.into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fills_use_pixel_centers_and_cap_rgb_at_alpha_for_the_last_partial_group() {
        use loom_shader_program::{Expr, Function, Program, Stmt, Type};
        let program = Program {
            kind: Kind::Fill,
            globals: vec![],
            global_values: vec![],
            functions: vec![Function {
                parameters: 0,
                locals: vec![],
                returns: Type::FLOAT4,
                body: vec![Stmt::Result(Some(Expr::Construct(
                    Type::FLOAT4,
                    vec![
                        Expr::Swizzle(Box::new(Expr::Input(Input::Position)), vec![0]),
                        Expr::Float(0.25),
                        Expr::Float(1.),
                        Expr::Float(0.75),
                    ],
                )))],
            }],
        };
        let mut fills = DocumentFills {
            remaining: 1024,
            ..Default::default()
        };
        let shader = SceneShader {
            name: "test".into(),
            arguments: Default::default(),
            seconds: 0.,
            moving: false,
            passes: Vec::new(),
            blurs: Vec::new(),
            starts: Vec::new(),
            columns: 0,
            textures: [None, None],
            instances: None,
            glyph_atlas: None,
        };
        let image = fills
            .draw(Machine::new(&program).unwrap(), Coster::cost(&program), &shader, [17., 1.], 1., &FillPictures::default())
            .unwrap();
        assert_eq!(image.pixels.len(), 17 * 4);
        assert_eq!(&image.pixels[..4], &[128, 64, 191, 191]);
        assert_eq!(&image.pixels[64..], &[191, 64, 191, 191]);
    }
    #[test]
    fn an_unchanged_moving_fill_leaves_the_work_of_the_frame_to_the_next_one() {
        use loom_shader_program::{Function, Program, Stmt, Type};
        let program = Program {
            kind: Kind::Fill,
            globals: vec![],
            global_values: vec![],
            functions: vec![Function {
                parameters: 0,
                locals: vec![],
                returns: Type::FLOAT4,
                body: vec![Stmt::Result(Some(Expr::Construct(Type::FLOAT4, vec![Expr::Float(1.)])))],
            }],
        };
        let shader = |seconds| SceneShader {
            name: "test".into(),
            arguments: Default::default(),
            seconds,
            moving: true,
            passes: Vec::new(),
            blurs: Vec::new(),
            starts: Vec::new(),
            columns: 0,
            textures: [None, None],
            instances: None,
            glyph_atlas: None,
        };
        let mut fills = DocumentFills::default();
        let mut frame = |times: [f32; 2]| {
            fills.kept.retain(|_, kept| std::mem::take(&mut kept.shown));
            (fills.spent, fills.remaining) = (0., 4 * 1024 * 1024);
            [0, 1].map(|at| {
                let machine = || Machine::with_slopes(&program).ok();
                let still = FillPictures::default();
                fills.keep(Some(InstanceId(at as u64)), 16 * 1000, &shader(times[at]), [100., 100.], 1., &still, machine).unwrap().width
            })
        };
        assert_eq!(frame([0., 0.]), [45, 8]);
        assert_eq!(frame([0., 0.]), [45, 45]);
        assert_eq!(frame([1., 0.]), [45, 8]);
    }
    #[test]
    fn a_fill_reads_the_slopes_between_neighbour_pixels() {
        use loom_shader_program::{Binary, Expr, Function, Program, Stmt, Type};
        let part = |k| Expr::Swizzle(Box::new(Expr::Input(Input::Position)), vec![k]);
        let square = |k| Expr::Binary(Binary::Multiply, Box::new(part(k)), Box::new(part(k)));
        let slope = |k, x| {
            Expr::Binary(Binary::Divide, Box::new(Expr::Intrinsic(k, vec![x])), Box::new(Expr::Float(51.)))
        };
        let program = Program {
            kind: Kind::Fill,
            globals: vec![],
            global_values: vec![],
            functions: vec![Function {
                parameters: 0,
                locals: vec![],
                returns: Type::FLOAT4,
                body: vec![Stmt::Result(Some(Expr::Construct(
                    Type::FLOAT4,
                    vec![
                        slope(Intrinsic::Dfdx, square(0)),
                        slope(Intrinsic::Dfdy, square(1)),
                        slope(Intrinsic::Fwidth, Expr::Binary(Binary::Add, Box::new(square(0)), Box::new(square(1)))),
                        Expr::Float(1.),
                    ],
                )))],
            }],
        };
        let mut fills = DocumentFills { remaining: 1024, ..Default::default() };
        let shader = SceneShader {
            name: "test".into(),
            arguments: Default::default(),
            seconds: 0.,
            moving: false,
            passes: Vec::new(),
            blurs: Vec::new(),
            starts: Vec::new(),
            columns: 0,
            textures: [None, None],
            instances: None,
            glyph_atlas: None,
        };
        let machine = Machine::with_slopes(&program).unwrap();
        let image = fills.draw(machine, Coster::cost(&program), &shader, [9., 3.], 1., &FillPictures::default()).unwrap();
        let at = |x: usize, y: usize| <[u8; 4]>::try_from(&image.pixels[(y * 9 + x) * 4..][..4]).unwrap();
        assert_eq!(at(0, 0), [10, 10, 20, 255]);
        assert_eq!(at(1, 1), [10, 10, 20, 255]);
        assert_eq!(at(2, 0), [30, 10, 40, 255]);
        assert_eq!(at(8, 2), [90, 30, 120, 255]);
    }
    #[test]
    fn the_cost_of_a_dot_product_and_a_refraction_counts_every_component() {
        use loom_shader_program::{Expr, Function, Program, Stmt, Type};
        let place = || Expr::Input(Input::Position);
        let cost = |value: Expr, returns: Type| {
            Coster::cost(&Program {
                kind: Kind::Fill,
                globals: vec![],
                global_values: vec![],
                functions: vec![Function { parameters: 0, locals: vec![], returns, body: vec![Stmt::Result(Some(value))] }],
            })
        };
        assert_eq!(cost(Expr::Intrinsic(Intrinsic::Dot, vec![place(), place()]), Type::FLOAT), 1 + 1 + 2 + 1);
        let bent = |ratio| cost(Expr::Intrinsic(Intrinsic::Refract, vec![place(), place(), ratio]), Type::FLOAT2);
        assert_eq!(bent(Expr::Float(0.5)), 1 + 2 + 18 + 2);
        assert_eq!(bent(Expr::Swizzle(Box::new(place()), vec![0])), 1 + 2 + 19 + 2);
    }
    #[test]
    fn fills_sample_value_textures_through_input_zero() {
        use loom_runtime::display::{ShaderTexture, TextureFilter, TextureSource, TextureWrap};
        use loom_shader_program::{Expr, Function, Program, Stmt, Type};
        let program = Program {
            kind: Kind::Fill,
            globals: vec![],
            global_values: vec![],
            functions: vec![Function {
                parameters: 0,
                locals: vec![],
                returns: Type::FLOAT4,
                body: vec![Stmt::Result(Some(Expr::Sample(
                    Image::Input0,
                    Box::new(Expr::Construct(
                        Type::FLOAT2,
                        vec![Expr::Float(0.75), Expr::Float(0.5)],
                    )),
                    None,
                )))],
            }],
        };
        let mut fills = DocumentFills {
            remaining: 1024,
            ..Default::default()
        };
        let shader = SceneShader {
            name: "test".into(),
            arguments: Default::default(),
            seconds: 0.,
            moving: false,
            passes: Vec::new(),
            blurs: Vec::new(),
            starts: Vec::new(),
            columns: 0,
            textures: [
                Some(ShaderTexture {
                    source: TextureSource::Numbers { width: 2, height: 1, values: Arc::from([0.25_f32, 0.5]) },
                    wrap: TextureWrap::Clamp,
                    filter: TextureFilter::Nearest,
                }),
                None,
            ],
            instances: None,
            glyph_atlas: None,
        };
        let image = fills
            .draw(Machine::new(&program).unwrap(), Coster::cost(&program), &shader, [2., 1.], 1., &FillPictures::default())
            .unwrap();
        assert_eq!(&image.pixels[..4], &[128, 0, 0, 255]);
    }
    #[test]
    fn a_fill_reads_the_picture_of_an_element_at_the_level_of_its_pixels() {
        use loom_runtime::display::{ShaderTexture, TextureFilter, TextureSource, TextureWrap};
        use loom_shader_program::{Function, Program, Stmt, Type};
        let place = Expr::Binary(Binary::Divide, Box::new(Expr::Input(Input::Position)), Box::new(Expr::Input(Input::Size)));
        let program = Program {
            kind: Kind::Fill,
            globals: vec![],
            global_values: vec![],
            functions: vec![Function {
                parameters: 0,
                locals: vec![],
                returns: Type::FLOAT4,
                body: vec![Stmt::Result(Some(Expr::Sample(Image::Input1, Box::new(place), None)))],
            }],
        };
        let element = |filter| ShaderTexture { source: TextureSource::Element("base".into()), wrap: TextureWrap::Zero, filter };
        let shader = |filter| SceneShader {
            name: "test".into(),
            arguments: Default::default(),
            seconds: 0.,
            moving: false,
            passes: Vec::new(),
            blurs: Vec::new(),
            starts: Vec::new(),
            columns: 0,
            textures: [None, Some(element(filter))],
            instances: None,
            glyph_atlas: None,
        };
        let stripes: Vec<u8> = (0..64).flat_map(|at| if at % 2 == 0 { [255; 4] } else { [0; 4] }).collect();
        let given = |is_reduced| FillPictures { shown: [None, FillPicture::new(8, 8, &stripes, is_reduced)], is_moving: false };
        let mut fills = DocumentFills { remaining: 1 << 20, ..Default::default() };
        let mut drawn = |filter, pictures: &FillPictures, side: f64| {
            let machine = || Machine::new(&program).ok();
            fills.keep(Some(InstanceId(1)), 16, &shader(filter), [side; 2], 1., pictures, machine).unwrap()
        };
        let sharp = drawn(TextureFilter::Linear, &given(false), 8.);
        assert_eq!(sharp.pixels[..8], [255, 255, 255, 255, 0, 0, 0, 0]);
        let reduced = given(true);
        let soft = drawn(TextureFilter::Trilinear, &reduced, 4.);
        assert!(soft.pixels.iter().all(|&v| v == 128));
        assert!(Arc::ptr_eq(&soft.pixels, &drawn(TextureFilter::Trilinear, &reduced, 4.).pixels));
        assert!(!Arc::ptr_eq(&soft.pixels, &drawn(TextureFilter::Trilinear, &given(true), 4.).pixels));
        let missing = drawn(TextureFilter::Trilinear, &FillPictures::default(), 4.);
        assert!(missing.pixels.iter().all(|&v| v == 0));
    }

    #[test]
    fn document_fill_dimensions_obey_the_side_and_work_limits() {
        assert_eq!(dimensions([336., 212.], 2., 10., 2e7), Some([672, 424]));
        assert_eq!(dimensions([1024., 512.], 2., 1., 2e7), Some([1024, 512]));
        assert_eq!(dimensions([1000., 500.], 1., 160., 2e7), Some([500, 250]));
        assert_eq!(dimensions([1., 1.], 1., 2e7 + 1., 2e7), None);
        assert_eq!(dimensions([f64::INFINITY, 50.], 2., 1., 2e7), None);
        assert_eq!(dimensions([30., 0.], 2., 1., 2e7), None);
    }

    #[test]
    fn pack_instances_resolves_glyph_cells_and_atlas_samples_alpha() {
        let mut by_glyph = HashMap::new();
        let cell = AtlasCell {
            uv: [0.0, 0.0, 1.0, 1.0],
            size: [4.0, 4.0],
            offset: [2.0, 2.0],
        };
        by_glyph.insert(Arc::from("S"), cell.clone());
        let atlas = GlyphAtlas {
            width: 2,
            height: 2,
            alpha: Arc::from([255_u8, 255, 255, 255]),
            by_glyph,
            ordered: vec![cell],
        };
        let instances = [
            ShaderInstance {
                values: [10.0, 12.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 2.0, 3.0, 4.0],
                cell: 0,
                glyph: Some(Arc::from("S")),
            },
            ShaderInstance {
                values: [10.0, 12.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0],
                cell: 0,
                glyph: Some(Arc::from("Z")),
            },
        ];
        let (packed, quads) = pack_instances(&instances, Some(&atlas));
        assert_eq!(packed.len(), 40);
        assert_eq!(quads.len(), 1);
        assert_eq!(&packed[0..4], &[12.0, 14.0, 4.0, 4.0]);
        assert_eq!(&packed[16..20], &[0.0, 0.0, 4.0, 4.0]);
        assert_eq!(packed[24], 0.0);
        assert_eq!(atlas.sample([0.5, 0.5]), [1.0; 4]);
    }

    #[test]
    fn draw_step_samples_previous_fill_image_at_fractional_scale() {
        use loom_shader_program::{Expr, Function, Program, Stmt, Type};
        let base_program = Program {
            kind: Kind::Fill,
            globals: vec![],
            global_values: vec![],
            functions: vec![Function {
                parameters: 0,
                locals: vec![],
                returns: Type::FLOAT4,
                body: vec![Stmt::Result(Some(Expr::Construct(
                    Type::FLOAT4,
                    vec![
                        Expr::Float(0.25),
                        Expr::Float(0.5),
                        Expr::Float(0.75),
                        Expr::Float(1.0),
                    ],
                )))],
            }],
        };
        let pass_program = Program {
            kind: Kind::Fill,
            globals: vec![],
            global_values: vec![],
            functions: vec![Function {
                parameters: 0,
                locals: vec![],
                returns: Type::FLOAT4,
                body: vec![Stmt::Result(Some(Expr::Sample(
                    Image::Source,
                    Box::new(Expr::Binary(
                        Binary::Divide,
                        Box::new(Expr::Input(Input::Position)),
                        Box::new(Expr::Input(Input::Size)),
                    )),
                    None,
                )))],
            }],
        };
        let mut fills = DocumentFills {
            remaining: 1024,
            ..Default::default()
        };
        let shader = SceneShader {
            name: "base".into(),
            arguments: Default::default(),
            seconds: 0.,
            moving: false,
            passes: Vec::new(),
            blurs: Vec::new(),
            starts: Vec::new(),
            columns: 0,
            textures: [None, None],
            instances: None,
            glyph_atlas: None,
        };
        let pictures = FillPictures::default();
        let base = fills
            .draw_step(
                Machine::new(&base_program).unwrap(),
                Coster::cost(&base_program),
                &shader.arguments,
                &shader,
                [8, 8],
                [8., 8.],
                &pictures,
                None,
            )
            .unwrap();
        let sampled = sample_rgba(base.width, base.height, &base.pixels, [0.5, 0.5]);
        assert!((sampled[0] - 0.25).abs() < 0.02);
        assert!((sampled[1] - 0.5).abs() < 0.02);
        assert!((sampled[2] - 0.75).abs() < 0.02);
        assert!((sampled[3] - 1.0).abs() < 0.02);
        let scaled = fills
            .draw_step(
                Machine::new(&pass_program).unwrap(),
                Coster::cost(&pass_program),
                &shader.arguments,
                &shader,
                [2, 2],
                [8., 8.],
                &pictures,
                Some(&base),
            )
            .unwrap();
        assert_eq!([scaled.width, scaled.height], [2, 2]);
        assert_eq!(scaled.pixels.len(), 16);
        assert_eq!(&scaled.pixels[..4], &[64, 128, 191, 255]);
    }
}
