use crate::contact_coloring::Run;
use crate::contact_softness::ContactSoftness;
#[cfg(target_arch = "x86_64")]
use crate::fused;
use crate::joint_rows::{self, JointRun};
use crate::lanes::{F4, I4, LANES, Lanes, Two, transpose};
use crate::math::{cross, cross_sv, dot, right_perp};
use crate::physics_world::body_flags::DYNAMIC;
use crate::shared_state::SharedState;
use crate::touches::{Contacts, TouchPoint};
use crate::types::BodySim;
use std::array::{from_fn, from_mut, from_ref};

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct PointW {
    pub ax: F4,
    pub ay: F4,
    pub bx: F4,
    pub by: F4,
    pub base: F4,
    pub n_imp: F4,
    pub t_imp: F4,
    pub max_n: F4,
    pub n_mass: F4,
    pub t_mass: F4,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Masses {
    pub m_a: F4,
    pub i_a: F4,
    pub m_b: F4,
    pub i_b: F4,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Bundle {
    pub a: I4,
    pub b: I4,
    pub nx: F4,
    pub ny: F4,
    pub friction: F4,
    pub masses: Masses,
    pub write_a: u8,
    pub write_b: u8,
    pub fixed: u8,
    pub rolls: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Rolling {
    pub resistance: F4,
    pub mass: F4,
    pub impulse: F4,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Bounce {
    pub restitution: F4,
    pub speed: [F4; 2],
}

#[derive(Debug, Default)]
pub(crate) struct Part {
    first: usize,
    count: usize,
    points_each: usize,
    apart: bool,
    bundles: Vec<Bundle>,
    points: Vec<PointW>,
    rolling: Vec<Rolling>,
    bounces: Vec<Bounce>,
}

fn renew<T: Copy + Default>(rows: &mut Vec<T>, count: usize) {
    rows.clear();
    rows.reserve_exact(count);
    rows.resize(count, T::default());
}

impl Part {
    pub fn set(&mut self, first: usize, count: usize, run: Run) {
        (self.first, self.count, self.points_each, self.apart) = (first, count, run.points, run.apart);
    }

    pub fn bytes(&self) -> usize {
        self.bundles.capacity() * size_of::<Bundle>()
            + self.points.capacity() * size_of::<PointW>()
            + self.rolling.capacity() * size_of::<Rolling>()
            + self.bounces.capacity() * size_of::<Bounce>()
    }

    pub fn prepare(&mut self, states: &[SharedState], sims: &[BodySim], contacts: &Contacts, slots: &[i32]) {
        let (count, points_each) = (self.count, self.points_each);
        renew(&mut self.bundles, count);
        renew(&mut self.points, count * points_each);
        self.rolling.clear();
        self.bounces.clear();
        let slots = slots[self.first * LANES..][..count * LANES].chunks_exact(LANES);
        let points = self.points.chunks_exact_mut(points_each);
        for (k, ((bundle, ps), slots)) in self.bundles.iter_mut().zip(points).zip(slots).enumerate() {
            let first = &contacts[slots[0] as usize];
            for (j, ci) in slots.iter().copied().enumerate() {
                if ci < 0 {
                    bundle.a.0[j] = first.body_a;
                    bundle.b.0[j] = first.body_b;
                    continue;
                }
                let (c, touch) = (&contacts[ci as usize], contacts.touch(ci as usize));
                let a = c.body_a as usize;
                let b = c.body_b as usize;
                bundle.a.0[j] = c.body_a;
                bundle.b.0[j] = c.body_b;
                let (va, vb) = (states[a].load(), states[b].load());
                if va.flags & DYNAMIC != 0 {
                    bundle.write_a |= 1 << j;
                }
                if vb.flags & DYNAMIC != 0 {
                    bundle.write_b |= 1 << j;
                }
                let BodySim { inv_mass: ma, inv_i: ia, .. } = sims[a];
                let BodySim { inv_mass: mb, inv_i: ib, .. } = sims[b];
                bundle.masses.m_a.0[j] = ma;
                bundle.masses.i_a.0[j] = ia;
                bundle.masses.m_b.0[j] = mb;
                bundle.masses.i_b.0[j] = ib;
                if ma == 0.0 || mb == 0.0 {
                    bundle.fixed |= 1 << j;
                }
                let n = touch.normal;
                let t = right_perp(n);
                bundle.nx.0[j] = n.x;
                bundle.ny.0[j] = n.y;
                bundle.friction.0[j] = touch.friction;
                if touch.rolling_resistance > 0.0 {
                    if self.rolling.is_empty() {
                        renew(&mut self.rolling, count);
                    }
                    let row = &mut self.rolling[k];
                    row.resistance.0[j] = touch.rolling_resistance;
                    let kr = ia + ib;
                    row.mass.0[j] = if kr > 0.0 { 1.0 / kr } else { 0.0 };
                    bundle.rolls = true;
                }
                let speed = |ra, rb| dot(n, vb.v + cross_sv(vb.w, rb) - va.v - cross_sv(va.w, ra));
                if touch.restitution > 0.0 {
                    if self.bounces.is_empty() {
                        renew(&mut self.bounces, count);
                    }
                    let [p0, p1] = &touch.points;
                    let row = &mut self.bounces[k];
                    row.restitution.0[j] = touch.restitution;
                    row.speed[0].0[j] = speed(p0.anchor_a, p0.anchor_b);
                    if points_each == 2 && c.points > 1 {
                        row.speed[1].0[j] = speed(p1.anchor_a, p1.anchor_b);
                    }
                }
                let prep = |mp: &TouchPoint, p: &mut PointW| {
                    let ra = mp.anchor_a;
                    let rb = mp.anchor_b;
                    p.ax.0[j] = ra.x;
                    p.ay.0[j] = ra.y;
                    p.bx.0[j] = rb.x;
                    p.by.0[j] = rb.y;
                    p.n_imp.0[j] = mp.normal_impulse;
                    p.t_imp.0[j] = mp.tangent_impulse;
                    p.base.0[j] = mp.separation - dot(rb - ra, n);
                    let mass = |axis| {
                        let ca = cross(ra, axis);
                        let cb = cross(rb, axis);
                        let k = ma + mb + ia * ca * ca + ib * cb * cb;
                        if k > 0.0 { 1.0 / k } else { 0.0 }
                    };
                    p.n_mass.0[j] = mass(n);
                    p.t_mass.0[j] = mass(t);
                };
                prep(&touch.points[0], &mut ps[0]);
                if points_each == 2 && c.points > 1 {
                    prep(&touch.points[1], &mut ps[1]);
                }
            }
        }
    }

    pub fn store(&self, contacts: &mut Contacts, slots: &[i32]) {
        let slots = slots[self.first * LANES..].chunks_exact(LANES);
        for (ps, slots) in self.points.chunks_exact(self.points_each).zip(slots) {
            for (lane, ci) in slots.iter().copied().enumerate() {
                if ci < 0 {
                    continue;
                }
                let count = contacts[ci as usize].points;
                let Some(touch) = contacts.touch_mut(ci as usize) else { continue };
                let store = |mp: &mut TouchPoint, p: &PointW| {
                    mp.normal_impulse = p.n_imp.0[lane];
                    mp.tangent_impulse = p.t_imp.0[lane];
                    mp.max_normal_impulse = p.max_n.0[lane];
                };
                store(&mut touch.points[0], &ps[0]);
                if ps.len() == 2 && count > 1 {
                    store(&mut touch.points[1], &ps[1]);
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Motion<T> {
    vx: T,
    vy: T,
    w: T,
    flags: T,
}

struct Turn<T> {
    dpx: T,
    dpy: T,
    dqs: T,
}

struct Pair<T> {
    a: Motion<T>,
    b: Motion<T>,
}

struct Shares<T> {
    m_a: T,
    i_a: T,
    m_b: T,
    i_b: T,
}

struct Arms<T> {
    ax: T,
    ay: T,
    bx: T,
    by: T,
}

#[inline(always)]
fn wide<T: Lanes, R, const N: usize>(rows: &[R; N], field: impl Fn(&R) -> F4) -> T {
    T::load(0, &|i| field(&rows[i]))
}

#[inline(always)]
fn put<T: Lanes, R, const N: usize>(rows: &mut [R; N], value: T, field: impl Fn(&mut R) -> &mut F4) {
    value.store(0, &mut |i, value| *field(&mut rows[i]) = value);
}

#[inline(always)]
fn gather<const HALF: usize>(states: &[SharedState], ids: I4) -> [F4; LANES] {
    let row = |i: i32| {
        let s = &states[i as usize];
        if HALF == 0 { s.motion() } else { s.place() }
    };
    let [a, b, c, d] = ids.0;
    transpose([row(a), row(b), row(c), row(d)])
}

impl<T: Lanes> Motion<T> {
    #[inline(always)]
    fn gather<const N: usize>(states: &[SharedState], c: &[Bundle; N], ids: impl Fn(&Bundle) -> I4) -> Self {
        let mut rows = [[F4::ZERO; LANES]; N];
        for (row, c) in rows.iter_mut().zip(c) {
            *row = gather::<0>(states, ids(c));
        }
        Self {
            vx: wide(&rows, |r| r[0]),
            vy: wide(&rows, |r| r[1]),
            w: wide(&rows, |r| r[2]),
            flags: wide(&rows, |r| r[3]),
        }
    }

    #[inline(always)]
    fn scatter<const N: usize>(
        self,
        states: &[SharedState],
        c: &[Bundle; N],
        ids: impl Fn(&Bundle) -> (I4, u8),
    ) {
        let mut rows = [[F4::ZERO; LANES]; N];
        put(&mut rows, self.vx, |r| &mut r[0]);
        put(&mut rows, self.vy, |r| &mut r[1]);
        put(&mut rows, self.w, |r| &mut r[2]);
        put(&mut rows, self.flags, |r| &mut r[3]);
        for (rows, c) in rows.into_iter().zip(c) {
            let (ids, mask) = ids(c);
            for (lane, motion) in transpose(rows).into_iter().enumerate() {
                if mask & (1 << lane) != 0 {
                    states[ids.0[lane] as usize].set_motion(motion);
                }
            }
        }
    }
}

impl<T: Lanes> Turn<T> {
    #[inline(always)]
    fn gather<const N: usize>(states: &[SharedState], c: &[Bundle; N], ids: impl Fn(&Bundle) -> I4) -> Self {
        let mut rows = [[F4::ZERO; LANES]; N];
        for (row, c) in rows.iter_mut().zip(c) {
            *row = gather::<1>(states, ids(c));
        }
        Self { dpx: wide(&rows, |r| r[0]), dpy: wide(&rows, |r| r[1]), dqs: wide(&rows, |r| r[3]) }
    }
}

impl<T: Lanes> Shares<T> {
    #[inline(always)]
    fn load<const N: usize>(c: &[Bundle; N]) -> Self {
        Self {
            m_a: wide(c, |c| c.masses.m_a),
            i_a: wide(c, |c| c.masses.i_a),
            m_b: wide(c, |c| c.masses.m_b),
            i_b: wide(c, |c| c.masses.i_b),
        }
    }
}

impl<T: Lanes> Arms<T> {
    #[inline(always)]
    fn load<const N: usize, const P: usize>(p: &[[PointW; P]; N], j: usize) -> Self {
        Self { ax: wide(p, |p| p[j].ax), ay: wide(p, |p| p[j].ay), bx: wide(p, |p| p[j].bx), by: wide(p, |p| p[j].by) }
    }
}

impl<T: Lanes> Pair<T> {
    #[inline(always)]
    fn gather<const N: usize>(states: &[SharedState], c: &[Bundle; N]) -> Self {
        Self { a: Motion::gather(states, c, |c| c.a), b: Motion::gather(states, c, |c| c.b) }
    }

    #[inline(always)]
    fn scatter<const N: usize>(self, states: &[SharedState], c: &[Bundle; N]) {
        self.a.scatter(states, c, |c| (c.a, c.write_a));
        self.b.scatter(states, c, |c| (c.b, c.write_b));
    }

    #[inline(always)]
    fn speed(&self, r: &Arms<T>) -> (T, T) {
        let (a, b) = (&self.a, &self.b);
        (
            T::nmad(b.w, r.by, b.vx) - T::nmad(a.w, r.ay, a.vx),
            T::mad(b.w, r.bx, b.vy) - T::mad(a.w, r.ax, a.vy),
        )
    }

    #[inline(always)]
    fn push(&mut self, r: &Arms<T>, px: T, py: T, m: &Shares<T>) {
        let (a, b) = (&mut self.a, &mut self.b);
        a.vx = T::nmad(m.m_a, px, a.vx);
        a.vy = T::nmad(m.m_a, py, a.vy);
        a.w = T::nmad(m.i_a, T::nmad(r.ay, px, r.ax * py), a.w);
        b.vx = T::mad(m.m_b, px, b.vx);
        b.vy = T::mad(m.m_b, py, b.vy);
        b.w = T::mad(m.i_b, T::nmad(r.by, px, r.bx * py), b.w);
    }

    #[inline(always)]
    fn push_normal<const N: usize, const P: usize>(
        &mut self,
        points: &mut [[PointW; P]; N],
        j: usize,
        r: &Arms<T>,
        (nx, ny): (T, T),
        next: T,
        m: &Shares<T>,
    ) {
        let applied = next - wide(points, |p| p[j].n_imp);
        put(points, next, |p| &mut p[j].n_imp);
        let most = T::max(wide(points, |p| p[j].max_n), applied);
        put(points, most, |p| &mut p[j].max_n);
        self.push(r, applied * nx, applied * ny, m);
    }

    #[inline(always)]
    fn turn<const N: usize>(&mut self, c: &[Bundle; N], impulses: &[F4; N], m: &Shares<T>) {
        let rolls = |w: T, turned: T| {
            let mut rows = [F4::ZERO; N];
            put(&mut rows, w, |row| row);
            turned.store(0, &mut |i, turned| {
                if c[i].rolls {
                    rows[i] = turned;
                }
            });
            wide(&rows, |&row| row)
        };
        let impulse: T = wide(impulses, |&row| row);
        self.a.w = rolls(self.a.w, T::nmad(m.i_a, impulse, self.a.w));
        self.b.w = rolls(self.b.w, T::mad(m.i_b, impulse, self.b.w));
    }
}

trait Kernel {
    fn run<T: Lanes, const N: usize, const P: usize>(
        &self,
        states: &[SharedState],
        c: &mut [Bundle; N],
        points: &mut [[PointW; P]; N],
        rolling: Option<&mut [Rolling; N]>,
        bounces: Option<&[Bounce; N]>,
    );
}

struct WarmStart;

impl Kernel for WarmStart {
    #[inline(always)]
    fn run<T: Lanes, const N: usize, const P: usize>(
        &self,
        states: &[SharedState],
        c: &mut [Bundle; N],
        points: &mut [[PointW; P]; N],
        rolling: Option<&mut [Rolling; N]>,
        _: Option<&[Bounce; N]>,
    ) {
        let mut pair = Pair::<T>::gather(states, c);
        let m = Shares::load(c);
        let (nx, ny) = (wide(c, |c| c.nx), wide(c, |c| c.ny));
        for j in 0..P {
            let (n_imp, t_imp) = (wide(points, |p| p[j].n_imp), wide(points, |p| p[j].t_imp));
            let px = T::mad(n_imp, nx, t_imp * ny);
            let py = T::nmad(t_imp, nx, n_imp * ny);
            pair.push(&Arms::load(points, j), px, py, &m);
        }
        if let Some(rolling) = rolling {
            pair.turn(c, &rolling.map(|row| row.impulse), &m);
        }
        pair.scatter(states, c);
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct SoftRow {
    pub bias_rate: F4,
    pub mass_scale: F4,
    pub impulse_scale: F4,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Solve {
    pub inv_h: f32,
    pub max_bias: f32,
    pub softness: [SoftRow; 1 << LANES],
}

impl Solve {
    pub fn push(inv_h: f32, max_bias: f32, soft: ContactSoftness, fixed: ContactSoftness) -> Self {
        let softness = from_fn(|bits| {
            let pick = |field: fn(&ContactSoftness) -> f32| {
                F4(from_fn(|lane| field(if bits & 1 << lane == 0 { &soft } else { &fixed })))
            };
            SoftRow {
                bias_rate: pick(|s| s.bias_rate),
                mass_scale: pick(|s| s.mass_scale),
                impulse_scale: pick(|s| s.impulse_scale),
            }
        });
        Self { inv_h, max_bias, softness }
    }

    pub fn relax(inv_h: f32) -> Self {
        Self::push(inv_h, 0.0, ContactSoftness::RIGID, ContactSoftness::RIGID)
    }

    #[inline(always)]
    pub fn soft_row(&self, c: &Bundle) -> &SoftRow {
        &self.softness[usize::from(c.fixed) % (1 << LANES)]
    }
}

impl Kernel for Solve {
    #[inline(always)]
    fn run<T: Lanes, const N: usize, const P: usize>(
        &self,
        states: &[SharedState],
        c: &mut [Bundle; N],
        points: &mut [[PointW; P]; N],
        rolling: Option<&mut [Rolling; N]>,
        _: Option<&[Bounce; N]>,
    ) {
        let neg_max_bias = T::splat(-self.max_bias);
        let inv_h = T::splat(self.inv_h);
        let mut pair = Pair::<T>::gather(states, c);
        let da = Turn::<T>::gather(states, c, |c| c.a);
        let db = Turn::<T>::gather(states, c, |c| c.b);
        let m = Shares::load(c);
        let (nx, ny) = (wide(c, |c| c.nx), wide(c, |c| c.ny));
        let (dpx, dpy) = (db.dpx - da.dpx, db.dpy - da.dpy);
        let bias_rate: T = wide(c, |c| self.soft_row(c).bias_rate);
        let mass_scale = wide(c, |c| self.soft_row(c).mass_scale);
        let impulse_scale = wide(c, |c| self.soft_row(c).impulse_scale);
        let mut total = T::splat(0.0);
        let mut normal = [T::splat(0.0); P];
        for j in 0..P {
            let r = Arms::load(points, j);
            let ax = T::nmad(da.dqs, r.ay, r.ax);
            let ay = T::mad(da.dqs, r.ax, r.ay);
            let bx = T::nmad(db.dqs, r.by, r.bx);
            let by = T::mad(db.dqs, r.bx, r.by);
            let s = T::mad(dpx + bx - ax, nx, T::mad(dpy + by - ay, ny, wide(points, |p| p[j].base)));
            let soft = T::step(s, T::splat(0.0));
            let hard = T::splat(1.0) - soft;
            let bias = soft * (bias_rate * s).max(neg_max_bias) + hard * (s * inv_h);
            let (dvx, dvy) = pair.speed(&r);
            let vn = T::mad(dvx, nx, dvy * ny);
            let n_imp: T = wide(points, |p| p[j].n_imp);
            let mass: T = wide(points, |p| p[j].n_mass);
            let mass = mass * T::mad(soft, mass_scale, hard);
            let impulse = T::nmad(mass, vn + bias, -(soft * impulse_scale * n_imp));
            let next = (n_imp + impulse).max(T::splat(0.0));
            total = total + next;
            normal[j] = next;
            pair.push_normal(points, j, &r, (nx, ny), next, &m);
        }
        let (tx, ty) = (ny, -nx);
        let friction: T = wide(c, |c| c.friction);
        for j in 0..P {
            let r = Arms::load(points, j);
            let (dvx, dvy) = pair.speed(&r);
            let vt = T::mad(dvx, tx, dvy * ty);
            let most = friction * normal[j];
            let t_imp = wide(points, |p| p[j].t_imp);
            let next = T::nmad(wide(points, |p| p[j].t_mass), vt, t_imp).clamp(-most, most);
            put(points, next, |p| &mut p[j].t_imp);
            let applied = next - t_imp;
            pair.push(&r, applied * tx, applied * ty, &m);
        }
        if let Some(rolling) = rolling {
            let mut applied = [F4::ZERO; N];
            let mut limits = [F4::ZERO; N];
            put(&mut applied, pair.b.w - pair.a.w, |row| row);
            put(&mut limits, total, |row| row);
            for ((applied, limit), row) in applied.iter_mut().zip(limits).zip(rolling) {
                let limit = row.resistance * limit;
                let next = (row.impulse + -row.mass * *applied).clamp(-limit, limit);
                *applied = next - row.impulse;
                row.impulse = next;
            }
            pair.turn(c, &applied, &m);
        }
        pair.scatter(states, c);
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Restitution {
    pub threshold: f32,
}

impl Kernel for Restitution {
    #[inline(always)]
    fn run<T: Lanes, const N: usize, const P: usize>(
        &self,
        states: &[SharedState],
        c: &mut [Bundle; N],
        points: &mut [[PointW; P]; N],
        _: Option<&mut [Rolling; N]>,
        bounces: Option<&[Bounce; N]>,
    ) {
        let Some(bounces) = bounces else { return };
        let neg_threshold = T::splat(-self.threshold);
        let mut pair = Pair::<T>::gather(states, c);
        let m = Shares::load(c);
        let (nx, ny) = (wide(c, |c| c.nx), wide(c, |c| c.ny));
        let restitution = wide(bounces, |row| row.restitution);
        let has_e = T::splat(1.0) - T::step(restitution, T::splat(0.0));
        for j in 0..P {
            let r = Arms::load(points, j);
            let rel_v = wide(bounces, |row| row.speed[j]);
            let pressed = T::splat(1.0) - T::step(wide(points, |p| p[j].max_n), T::splat(0.0));
            let active = has_e * T::step(rel_v, neg_threshold) * pressed;
            let (dvx, dvy) = pair.speed(&r);
            let vn = T::mad(dvx, nx, dvy * ny);
            let n_imp: T = wide(points, |p| p[j].n_imp);
            let mass: T = wide(points, |p| p[j].n_mass);
            let impulse = -mass * T::mad(restitution, rel_v, vn);
            let next = active * (n_imp + impulse).max(T::splat(0.0)) + (T::splat(1.0) - active) * n_imp;
            pair.push_normal(points, j, &r, (nx, ny), next, &m);
        }
        pair.scatter(states, c);
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Stage<'a> {
    WarmStart,
    Solve(&'a Solve),
    Restitution(&'a Restitution),
}

#[derive(Clone, Copy, Debug)]
pub struct Kernels {
    run: fn(Stage, &mut Part, &[SharedState]),
    pub(crate) joints: JointRun,
}

impl Default for Kernels {
    fn default() -> Self {
        Self { run: run::<F4>, joints: joint_rows::run }
    }
}

impl Kernels {
    pub(crate) fn run(self, stage: Stage, part: &mut Part, states: &[SharedState]) {
        if part.bounces.is_empty() && matches!(stage, Stage::Restitution(_)) {
            return;
        }
        (self.run)(stage, part, states);
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2,fma")]
    pub fn fused() -> Self {
        Self { run: run_fused, joints: joint_rows::run_fused }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
fn run_fused(stage: Stage, part: &mut Part, states: &[SharedState]) {
    if part.points_each == 1 { fused_groups::<1>(stage, part, states) } else { fused_groups::<2>(stage, part, states) }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
fn fused_groups<const P: usize>(stage: Stage, part: &mut Part, states: &[SharedState]) {
    let size = if part.apart { 2 } else { 1 };
    let (points, _) = part.points.as_chunks_mut::<P>();
    let groups = part.bundles.chunks_mut(size).zip(points.chunks_mut(size));
    let mut nobody = (Bundle { a: I4([-1; LANES]), b: I4([-1; LANES]), ..Bundle::default() }, [PointW::default(); P]);
    macro_rules! each {
        ($sides:expr, $kernel:expr) => {
            let mut sides = $sides.chunks_mut(size);
            let mut missing = Default::default();
            for (c, p) in groups {
                let ([c0, c1 @ ..], [p0, p1 @ ..]) = (c, p) else { continue };
                let (c1, p1) = (c1.first_mut().unwrap_or(&mut nobody.0), p1.first_mut().unwrap_or(&mut nobody.1));
                let side = match sides.next() {
                    Some([s0, s1]) => Some([s0, s1]),
                    Some([s0]) => Some([s0, &mut missing]),
                    _ => None,
                };
                $kernel([c0, c1], [p0, p1], side);
            }
        };
    }
    match stage {
        Stage::WarmStart => {
            each!(part.rolling, |c, p, rolling| fused::warm_start(states, c, p, rolling));
        }
        Stage::Solve(solve) => {
            each!(part.rolling, |c, p, rolling| fused::solve(solve, states, c, p, rolling));
        }
        Stage::Restitution(e) => {
            each!(part.bounces, |c, p, bounces| fused::restitution(e, states, c, p, bounces));
        }
    }
}

#[inline(always)]
fn run<T: Lanes>(stage: Stage, part: &mut Part, states: &[SharedState]) {
    match stage {
        Stage::WarmStart => run_kernel::<T>(&WarmStart, part, states),
        Stage::Solve(solve) => run_kernel::<T>(solve, part, states),
        Stage::Restitution(restitution) => run_kernel::<T>(restitution, part, states),
    }
}

#[inline(always)]
fn run_kernel<T: Lanes>(kernel: &impl Kernel, part: &mut Part, states: &[SharedState]) {
    match (part.apart, part.points_each) {
        (true, 1) => run_groups::<Two<T>, T, 2, 1>(kernel, part, states),
        (true, _) => run_groups::<Two<T>, T, 2, 2>(kernel, part, states),
        _ => run_groups::<T, T, 1, 2>(kernel, part, states),
    }
}

#[inline(always)]
fn run_groups<T: Lanes, One: Lanes, const N: usize, const P: usize>(
    kernel: &impl Kernel,
    part: &mut Part,
    states: &[SharedState],
) {
    let (points, _) = part.points.as_chunks_mut::<P>();
    let (groups, last) = part.bundles.as_chunks_mut::<N>();
    let (group_points, last_points) = points.as_chunks_mut::<N>();
    let (rolling, last_rolling) = part.rolling.as_chunks_mut::<N>();
    let (bounces, last_bounces) = part.bounces.as_chunks::<N>();
    let (mut rolling, mut bounces) = (rolling.iter_mut(), bounces.iter());
    for (c, p) in groups.iter_mut().zip(group_points) {
        kernel.run::<T, N, P>(states, c, p, rolling.next(), bounces.next());
    }
    let (mut rolling, mut bounces) = (last_rolling.iter_mut(), last_bounces.iter());
    for (c, p) in last.iter_mut().zip(last_points) {
        let (rolling, bounces) = (rolling.next().map(from_mut), bounces.next().map(from_ref));
        kernel.run::<One, 1, P>(states, from_mut(c), from_mut(p), rolling, bounces);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contact_coloring::{ContactColoring, OVERFLOW};
    use crate::math::V2;
    use crate::physics_buffer::PhysicsBuffer;
    use crate::physics_world::body_flags::AWAKE;
    use crate::physics_world::contact_flags::TOUCHING;
    use crate::touches::Touch;
    use crate::types::{BodyState, Contact};

    struct Rig {
        states: Vec<SharedState>,
        contacts: Contacts,
        coloring: ContactColoring,
        parts: Vec<Part>,
    }

    fn shared(state: &BodyState) -> SharedState {
        let shared = SharedState::default();
        shared.store(state);
        shared
    }

    impl Rig {
        fn new(state: BodyState, touch: Touch, points: u8, copies: usize) -> Self {
            Self::between(state, touch, points, copies, |body| (0, body))
        }

        fn between(state: BodyState, touch: Touch, points: u8, copies: usize, pair: fn(i32) -> (i32, i32)) -> Self {
            let mut states = vec![BodyState { flags: AWAKE | DYNAMIC, ..state }; copies + 1];
            states[0] = BodyState::default();
            let mut sims = vec![BodySim { inv_mass: 1.0, inv_i: 1.0, ..BodySim::default() }; copies + 1];
            sims[0] = BodySim::default();
            let mut contacts = Contacts::default();
            for (body_a, body_b) in (1..=copies as i32).map(pair) {
                contacts.push(Contact { flags: TOUCHING, body_a, body_b, points, ..Contact::default() }, Some(touch));
            }
            let mut coloring = ContactColoring::default();
            let mut solved = PhysicsBuffer::default();
            let count = |c: &Contact, _| usize::from(c.points);
            coloring.color(contacts.list_mut(), &states, &mut solved, TOUCHING, count);
            let states: Vec<_> = states.iter().map(shared).collect();
            let mut first = 0;
            let mut parts = Vec::new();
            for run in coloring.runs(0..OVERFLOW + 1).filter(|run| run.bundles > 0) {
                let mut part = Part::default();
                part.set(first, run.bundles, run);
                part.prepare(&states, &sims, &contacts, coloring.slots());
                first += run.bundles;
                parts.push(part);
            }
            Self { states, contacts, coloring, parts }
        }

        fn run(&mut self, stage: Stage) -> BodyState {
            for part in &mut self.parts {
                Kernels::default().run(stage, part, &self.states);
            }
            let states: Vec<_> = self.states.iter().map(SharedState::load).collect();
            assert!(states[2..].iter().all(|state| *state == states[1]));
            assert_eq!(states[0], BodyState::default());
            states[1]
        }
    }

    #[test]
    fn scatter_masks_duplicate_indices_and_keeps_flag_bits() {
        let moving = BodyState { flags: 0x7fc0_1234, dp: V2::new(2.0, -1.0), ..BodyState::default() };
        let states = [BodyState::default(), moving].each_ref().map(shared);
        let c = [Bundle { a: I4([0, 1, 1, 0]), write_a: 2, ..Bundle::default() }];
        let mut v = Motion::<F4>::gather(&states, &c, |c| c.a);
        v.vx = F4([1.0, 2.0, 3.0, 4.0]);
        v.scatter(&states, &c, |c| (c.a, c.write_a));
        assert_eq!(states[0].load(), BodyState::default());
        assert_eq!(states[1].load().v.x, 2.0);
        assert_eq!(states[1].load().flags, 0x7fc0_1234);
        assert_eq!(Turn::<F4>::gather(&states, &c, |c| c.a).dpx, F4([0.0, 2.0, 2.0, 0.0]));
    }

    #[test]
    fn warm_start_applies_both_cached_impulses() {
        let mut touch = Touch { normal: V2::new(0.0, 1.0), ..Touch::default() };
        touch.points[0].normal_impulse = 2.0;
        touch.points[0].tangent_impulse = -0.5;
        touch.points[1].anchor_b = V2::new(-1.0, 0.0);
        touch.points[1].normal_impulse = 1.0;
        for copies in [1, 4, 5, 13] {
            let mut rig = Rig::new(BodyState::default(), touch, 2, copies);
            assert_eq!(rig.parts[0].bundles[0].write_b & 1, 1);
            assert_eq!(rig.parts[0].points[1].n_mass.0[0], 0.5);
            let state = rig.run(Stage::WarmStart);
            assert_eq!(state.v, V2::new(-0.5, 3.0));
            assert_eq!(state.w, -1.0);
        }
    }

    #[test]
    fn bias_relaxation_and_restitution_at_threshold() {
        let state = BodyState { v: V2::new(3.0, -4.0), w: 2.0, ..BodyState::default() };
        let (normal, friction, restitution, rolling_resistance) = (V2::new(0.0, 1.0), 0.5, 0.5, 0.25);
        let mut touch = Touch { normal, friction, restitution, rolling_resistance, ..Touch::default() };
        touch.points[0].separation = -0.25;
        let soft = ContactSoftness { bias_rate: 0.0, mass_scale: 0.5, impulse_scale: 0.5 };
        let fixed = ContactSoftness { bias_rate: 8.0, mass_scale: 1.0, impulse_scale: 0.0 };
        for copies in [1, 4, 5, 13] {
            let mut rig = Rig::new(state, touch, 1, copies);
            let state = rig.run(Stage::Solve(&Solve::push(60.0, 1.0, soft, fixed)));
            assert_eq!(state.v, V2::new(0.5, 1.0));
            assert_eq!(state.w, 0.75);
            let state = rig.run(Stage::Solve(&Solve::relax(60.0)));
            assert_eq!(state.v, V2::new(1.0, 0.0));
            assert_eq!(state.w, 1.0);
            let state = rig.run(Stage::Restitution(&Restitution { threshold: 4.0 }));
            assert_eq!(state.v.y.to_bits(), 2.0_f32.to_bits());
            rig.parts.iter().for_each(|part| part.store(&mut rig.contacts, rig.coloring.slots()));
            for i in 0..copies {
                let p = rig.contacts.touch(i).points[0];
                assert_eq!(p.normal_impulse, 6.0);
                assert_eq!(p.tangent_impulse, -2.0);
                assert_eq!(p.max_normal_impulse, 5.0);
            }
        }
    }

    #[test]
    fn spinning_lever_arms_do_not_create_separation() {
        for sine in [-0.8_f32, 0.0, 0.8] {
            let dq = V2::new((1.0 - sine * sine).sqrt(), sine);
            for (moves_a, copies) in [(false, 1), (false, 4), (false, 13), (true, 1), (true, 4), (true, 13)] {
                let side = if moves_a { 1.0 } else { -1.0 };
                let mut touch = Touch { normal: V2::new(0.0, 1.0), ..Touch::default() };
                let arm = V2::new(0.0, side * 0.1);
                *(if moves_a { &mut touch.points[0].anchor_a } else { &mut touch.points[0].anchor_b }) = arm;
                let state = BodyState { v: V2::new(0.0, side), dq, ..BodyState::default() };
                let mut rig =
                    Rig::between(state, touch, 1, copies, if moves_a { |body| (body, 0) } else { |body| (0, body) });
                let state = rig.run(Stage::Solve(&Solve::relax(60.0)));
                assert!(state.v.y.abs() < 1e-5);
                rig.parts.iter().for_each(|part| part.store(&mut rig.contacts, rig.coloring.slots()));
                let mut points = (0..copies).map(|i| rig.contacts.touch(i).points[0]);
                assert!(points.all(|point| (point.normal_impulse - 1.0).abs() < 1e-5));
            }
        }
    }
}
