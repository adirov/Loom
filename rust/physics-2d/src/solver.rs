use crate::body_steps::{self, BodyRun};
use crate::contact_coloring::Run;
use crate::contact_softness::ContactSoftness;
#[cfg(target_arch = "x86_64")]
use crate::fused;
use crate::joint_rows::{self, JointRun};
use crate::lanes::{F4, I4, LANES, Lanes, transpose};
use crate::math::{cross, cross_sv, dot, right_perp};
use crate::physics_world::body_flags::DYNAMIC;
use crate::shared_state::{LocalState, SharedState};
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
    separation: F4,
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
    relaxed: bool,
    bundles: Vec<Bundle>,
    points: Vec<PointW>,
    rolling: Vec<Rolling>,
    bounces: Vec<Bounce>,
}

fn resize<T: Copy + Default>(rows: &mut Vec<T>, count: usize) {
    rows.reserve_exact(count.saturating_sub(rows.len()));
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
        resize(&mut self.bundles, count);
        resize(&mut self.points, count * points_each);
        self.relaxed = false;
        self.rolling.clear();
        self.bounces.clear();
        let slots = slots[self.first * LANES..][..count * LANES].chunks_exact(LANES);
        let points = self.points.chunks_exact_mut(points_each);
        for (k, ((bundle, ps), slots)) in self.bundles.iter_mut().zip(points).zip(slots).enumerate() {
            let first = &contacts[slots[0] as usize];
            if !self.apart || slots[LANES - 1] < 0 {
                *bundle = Bundle::default();
                ps.fill(PointW::default());
            } else {
                (bundle.write_a, bundle.write_b, bundle.fixed, bundle.rolls) = (0, 0, 0, false);
                for p in &mut *ps {
                    p.max_n = F4::ZERO;
                }
            }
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
                let (fa, fb) = (states[a].flags(), states[b].flags());
                if fa & DYNAMIC != 0 {
                    bundle.write_a |= 1 << j;
                }
                if fb & DYNAMIC != 0 {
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
                        resize(&mut self.rolling, count);
                    }
                    let row = &mut self.rolling[k];
                    row.resistance.0[j] = touch.rolling_resistance;
                    let kr = ia + ib;
                    row.mass.0[j] = if kr > 0.0 { 1.0 / kr } else { 0.0 };
                    bundle.rolls = true;
                }
                if touch.restitution > 0.0 {
                    let (va, vb) = (states[a].velocity_row(), states[b].velocity_row());
                    let (va_v, va_w) = (crate::math::V2::new(va[0], va[1]), va[2]);
                    let (vb_v, vb_w) = (crate::math::V2::new(vb[0], vb[1]), vb[2]);
                    let speed = |ra, rb| dot(n, vb_v + cross_sv(vb_w, rb) - va_v - cross_sv(va_w, ra));
                    if self.bounces.is_empty() {
                        resize(&mut self.bounces, count);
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

pub(crate) trait BodyStates {
    fn gather_motion(&self, ids: I4) -> [F4; 3];
    fn gather_turn(&self, ids: I4) -> [F4; 3];
    fn scatter_motion(&mut self, ids: I4, mask: u8, vx: F4, vy: F4, w: F4);
}

impl BodyStates for &[SharedState] {
    #[inline(always)]
    fn gather_motion(&self, ids: I4) -> [F4; 3] {
        let [a, b, c, d] = ids.0;
        let [a, b, c, d] = [a, b, c, d].map(|i| self[i as usize].velocity_row());
        [F4([a[0], b[0], c[0], d[0]]), F4([a[1], b[1], c[1], d[1]]), F4([a[2], b[2], c[2], d[2]])]
    }

    #[inline(always)]
    fn gather_turn(&self, ids: I4) -> [F4; 3] {
        let [a, b, c, d] = ids.0;
        let [a, b, c, d] = [a, b, c, d].map(|i| self[i as usize].turn_row());
        [F4([a[0], b[0], c[0], d[0]]), F4([a[1], b[1], c[1], d[1]]), F4([a[2], b[2], c[2], d[2]])]
    }

    #[inline(always)]
    fn scatter_motion(&mut self, ids: I4, mask: u8, vx: F4, vy: F4, w: F4) {
        if mask == 0xF {
            self[ids.0[0] as usize].set_velocity_row(vx.0[0], vy.0[0], w.0[0]);
            self[ids.0[1] as usize].set_velocity_row(vx.0[1], vy.0[1], w.0[1]);
            self[ids.0[2] as usize].set_velocity_row(vx.0[2], vy.0[2], w.0[2]);
            self[ids.0[3] as usize].set_velocity_row(vx.0[3], vy.0[3], w.0[3]);
        } else if mask != 0 {
            for lane in 0..LANES {
                if mask & (1 << lane) != 0 {
                    self[ids.0[lane] as usize].set_velocity_row(vx.0[lane], vy.0[lane], w.0[lane]);
                }
            }
        }
    }
}

impl BodyStates for &mut [LocalState] {
    #[inline(always)]
    fn gather_motion(&self, ids: I4) -> [F4; 3] {
        let [a, b, c, d] = ids.0;
        let [vx, vy, w, _] = transpose([
            self[a as usize].motion,
            self[b as usize].motion,
            self[c as usize].motion,
            self[d as usize].motion,
        ]);
        [vx, vy, w]
    }

    #[inline(always)]
    fn gather_turn(&self, ids: I4) -> [F4; 3] {
        let [a, b, c, d] = ids.0;
        let [dpx, dpy, _, dqs] = transpose([
            self[a as usize].place,
            self[b as usize].place,
            self[c as usize].place,
            self[d as usize].place,
        ]);
        [dpx, dpy, dqs]
    }

    #[inline(always)]
    fn scatter_motion(&mut self, ids: I4, mask: u8, vx: F4, vy: F4, w: F4) {
        if mask == 0 {
            return;
        }
        let rows = transpose([vx, vy, w, F4::ZERO]);
        if mask == 0xF {
            self[ids.0[0] as usize].motion = rows[0];
            self[ids.0[1] as usize].motion = rows[1];
            self[ids.0[2] as usize].motion = rows[2];
            self[ids.0[3] as usize].motion = rows[3];
        } else {
            for (lane, row) in rows.into_iter().enumerate() {
                if mask & (1 << lane) != 0 {
                    self[ids.0[lane] as usize].motion = row;
                }
            }
        }
    }
}

impl<T: Lanes> Motion<T> {
    #[inline(always)]
    fn gather<S: BodyStates, const N: usize>(states: &S, c: &[Bundle; N], ids: impl Fn(&Bundle) -> I4) -> Self {
        let mut rows = [[F4::ZERO; 3]; N];
        for (row, c) in rows.iter_mut().zip(c) {
            *row = states.gather_motion(ids(c));
        }
        Self { vx: wide(&rows, |r| r[0]), vy: wide(&rows, |r| r[1]), w: wide(&rows, |r| r[2]) }
    }

    #[inline(always)]
    fn scatter<S: BodyStates, const N: usize>(
        self,
        states: &mut S,
        c: &[Bundle; N],
        ids: impl Fn(&Bundle) -> (I4, u8),
    ) {
        let mut rows = [[F4::ZERO; 3]; N];
        put(&mut rows, self.vx, |r| &mut r[0]);
        put(&mut rows, self.vy, |r| &mut r[1]);
        put(&mut rows, self.w, |r| &mut r[2]);
        for ([vx, vy, w], c) in rows.into_iter().zip(c) {
            let (ids, mask) = ids(c);
            states.scatter_motion(ids, mask, vx, vy, w);
        }
    }
}

impl<T: Lanes> Turn<T> {
    #[inline(always)]
    fn gather<S: BodyStates, const N: usize>(states: &S, c: &[Bundle; N], ids: impl Fn(&Bundle) -> I4) -> Self {
        let mut rows = [[F4::ZERO; 3]; N];
        for (row, c) in rows.iter_mut().zip(c) {
            *row = states.gather_turn(ids(c));
        }
        Self { dpx: wide(&rows, |r| r[0]), dpy: wide(&rows, |r| r[1]), dqs: wide(&rows, |r| r[2]) }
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
    fn gather<S: BodyStates, const N: usize>(states: &S, c: &[Bundle; N]) -> Self {
        Self { a: Motion::gather(states, c, |c| c.a), b: Motion::gather(states, c, |c| c.b) }
    }

    #[inline(always)]
    fn scatter<S: BodyStates, const N: usize>(self, states: &mut S, c: &[Bundle; N]) {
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
    fn run<T: Lanes, S: BodyStates, const N: usize, const P: usize>(
        &self,
        states: &mut S,
        c: &mut [Bundle; N],
        points: &mut [[PointW; P]; N],
        rolling: Option<&mut [Rolling; N]>,
        bounces: Option<&[Bounce; N]>,
    );
}

struct WarmStart;

impl Kernel for WarmStart {
    #[inline(always)]
    fn run<T: Lanes, S: BodyStates, const N: usize, const P: usize>(
        &self,
        states: &mut S,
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

struct Separation<T> {
    sa: T,
    sb: T,
    dx: T,
    dy: T,
}

impl<T: Lanes> Separation<T> {
    #[inline(always)]
    fn gather<S: BodyStates, const N: usize>(states: &S, c: &[Bundle; N]) -> Self {
        let a = Turn::<T>::gather(states, c, |c| c.a);
        let b = Turn::<T>::gather(states, c, |c| c.b);
        Self { sa: a.dqs, sb: b.dqs, dx: b.dpx - a.dpx, dy: b.dpy - a.dpy }
    }

    #[inline(always)]
    fn distance(&self, r: &Arms<T>, nx: T, ny: T, base: T) -> T {
        let ax = T::nmad(self.sa, r.ay, r.ax);
        let ay = T::mad(self.sa, r.ax, r.ay);
        let bx = T::nmad(self.sb, r.by, r.bx);
        let by = T::mad(self.sb, r.bx, r.by);
        T::mad(self.dx + bx - ax, nx, T::mad(self.dy + by - ay, ny, base))
    }
}

struct Push<'a, const REUSE: bool>(&'a Solve);

impl<const REUSE: bool> Kernel for Push<'_, REUSE> {
    #[inline(always)]
    fn run<T: Lanes, S: BodyStates, const N: usize, const P: usize>(
        &self,
        states: &mut S,
        c: &mut [Bundle; N],
        points: &mut [[PointW; P]; N],
        rolling: Option<&mut [Rolling; N]>,
        _: Option<&[Bounce; N]>,
    ) {
        let neg_max_bias = T::splat(-self.0.max_bias);
        let inv_h = T::splat(self.0.inv_h);
        let mut pair = Pair::<T>::gather(states, c);
        let relative = (!REUSE).then(|| Separation::<T>::gather(states, c));
        let m = Shares::load(c);
        let (nx, ny) = (wide(c, |c| c.nx), wide(c, |c| c.ny));
        let bias_rate: T = wide(c, |c| self.0.soft_row(c).bias_rate);
        let mass_scale = wide(c, |c| self.0.soft_row(c).mass_scale);
        let impulse_scale = wide(c, |c| self.0.soft_row(c).impulse_scale);
        let mut total = T::splat(0.0);
        let mut normal = [T::splat(0.0); P];
        for j in 0..P {
            let r = Arms::load(points, j);
            let s = match &relative {
                Some(delta) => delta.distance(&r, nx, ny, wide(points, |p| p[j].base)),
                None => wide(points, |p| p[j].separation),
            };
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

struct Relax<const KEEP: bool> {
    inv_h: f32,
}

impl<const KEEP: bool> Kernel for Relax<KEEP> {
    #[inline(always)]
    fn run<T: Lanes, S: BodyStates, const N: usize, const P: usize>(
        &self,
        states: &mut S,
        c: &mut [Bundle; N],
        points: &mut [[PointW; P]; N],
        rolling: Option<&mut [Rolling; N]>,
        _: Option<&[Bounce; N]>,
    ) {
        let inv_h = T::splat(self.inv_h);
        let zero = T::splat(0.0);
        let mut pair = Pair::<T>::gather(states, c);
        let relative = Separation::<T>::gather(states, c);
        let m = Shares::load(c);
        let (nx, ny) = (wide(c, |c| c.nx), wide(c, |c| c.ny));
        let mut total = zero;
        let mut normal = [zero; P];
        for j in 0..P {
            let r = Arms::load(points, j);
            let s = relative.distance(&r, nx, ny, wide(points, |p| p[j].base));
            if KEEP {
                put(points, s, |p| &mut p[j].separation);
            }
            let bias = s.max(zero) * inv_h;
            let (dvx, dvy) = pair.speed(&r);
            let vn = T::mad(dvx, nx, dvy * ny);
            let n_imp: T = wide(points, |p| p[j].n_imp);
            let mass: T = wide(points, |p| p[j].n_mass);
            let impulse = -mass * (vn + bias);
            let next = (n_imp + impulse).max(zero);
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
    fn run<T: Lanes, S: BodyStates, const N: usize, const P: usize>(
        &self,
        states: &mut S,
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
    Relax(&'a Solve),
    Restitution(&'a Restitution),
}

pub(crate) type PartRun = fn(Stage, &mut Part, &[SharedState]);

#[derive(Clone, Copy, Debug)]
pub struct Kernels {
    pub(crate) run: Option<PartRun>,
    pub(crate) bodies: BodyRun,
    pub(crate) joints: JointRun,
}

impl Default for Kernels {
    fn default() -> Self {
        Self { run: None, bodies: body_steps::run, joints: joint_rows::run }
    }
}

impl Kernels {
    pub(crate) fn run(self, stage: Stage, part: &mut Part, states: &[SharedState]) {
        if part.bounces.is_empty() && matches!(stage, Stage::Restitution(_)) {
            return;
        }
        self.run.unwrap_or(run::<F4>)(stage, part, states);
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2,fma")]
    pub fn fused() -> Self {
        Self { run: Some(run_fused), bodies: fused::bodies, joints: joint_rows::run_fused }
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
        Stage::Solve(solve) | Stage::Relax(solve) => {
            each!(part.rolling, |c, p, rolling| fused::solve(solve, states, c, p, rolling));
        }
        Stage::Restitution(e) => {
            each!(part.bounces, |c, p, bounces| fused::restitution(e, states, c, p, bounces));
        }
    }
}

#[cfg_attr(not(debug_assertions), inline(always))]
pub(crate) fn run_local(stage: Stage, part: &mut Part, states: &mut [LocalState]) {
    if part.bounces.is_empty() && matches!(stage, Stage::Restitution(_)) {
        return;
    }
    let mut access = states;
    match stage {
        Stage::WarmStart => run_kernel::<F4, _>(&WarmStart, part, &mut access),
        Stage::Solve(solve) if part.relaxed => run_kernel::<F4, _>(&Push::<true>(solve), part, &mut access),
        Stage::Solve(solve) => run_kernel::<F4, _>(&Push::<false>(solve), part, &mut access),
        Stage::Relax(solve) => {
            run_kernel::<F4, _>(&Relax::<true> { inv_h: solve.inv_h }, part, &mut access);
            part.relaxed = true;
        }
        Stage::Restitution(restitution) => run_kernel::<F4, _>(restitution, part, &mut access),
    }
}

#[inline(always)]
pub(crate) fn run<T: Lanes>(stage: Stage, part: &mut Part, mut states: &[SharedState]) {
    match stage {
        Stage::WarmStart => run_kernel::<T, _>(&WarmStart, part, &mut states),
        Stage::Solve(solve) => run_kernel::<T, _>(&Push::<false>(solve), part, &mut states),
        Stage::Relax(solve) => run_kernel::<T, _>(&Relax::<false> { inv_h: solve.inv_h }, part, &mut states),
        Stage::Restitution(restitution) => run_kernel::<T, _>(restitution, part, &mut states),
    }
}

#[inline(always)]
fn run_kernel<T: Lanes, S: BodyStates>(kernel: &impl Kernel, part: &mut Part, states: &mut S) {
    if part.points_each == 1 {
        run_groups::<T, T, S, 1, 1>(kernel, part, states);
    } else {
        run_groups::<T, T, S, 1, 2>(kernel, part, states);
    }
}

#[inline(always)]
fn run_groups<T: Lanes, One: Lanes, S: BodyStates, const N: usize, const P: usize>(
    kernel: &impl Kernel,
    part: &mut Part,
    states: &mut S,
) {
    let (points, _) = part.points.as_chunks_mut::<P>();
    let (groups, last) = part.bundles.as_chunks_mut::<N>();
    let (group_points, last_points) = points.as_chunks_mut::<N>();
    let (rolling, last_rolling) = part.rolling.as_chunks_mut::<N>();
    let (bounces, last_bounces) = part.bounces.as_chunks::<N>();
    let (mut rolling, mut bounces) = (rolling.iter_mut(), bounces.iter());
    for (c, p) in groups.iter_mut().zip(group_points) {
        kernel.run::<T, S, N, P>(states, c, p, rolling.next(), bounces.next());
    }
    let (mut rolling, mut bounces) = (last_rolling.iter_mut(), last_bounces.iter());
    for (c, p) in last.iter_mut().zip(last_points) {
        let (rolling, bounces) = (rolling.next().map(from_mut), bounces.next().map(from_ref));
        kernel.run::<One, S, 1, P>(states, from_mut(c), from_mut(p), rolling, bounces);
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

    impl Rig {
        fn new(state: BodyState, touch: Touch, points: u8, copies: usize) -> Self {
            Self::between(state, touch, points, copies, |body| (0, body))
        }

        fn between(state: BodyState, touch: Touch, points: u8, copies: usize, pair: fn(i32) -> (i32, i32)) -> Self {
            let moving = BodyState { flags: AWAKE | DYNAMIC, ..state };
            let states: Vec<_> =
                (0..=copies).map(|i| SharedState::from(if i == 0 { BodyState::default() } else { moving })).collect();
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
        let states = [BodyState::default(), moving].map(SharedState::from);
        let c = [Bundle { a: I4([0, 1, 1, 0]), write_a: 2, ..Bundle::default() }];
        let mut view = &states[..];
        let mut v = Motion::<F4>::gather(&view, &c, |c| c.a);
        v.vx = F4([1.0, 2.0, 3.0, 4.0]);
        v.scatter(&mut view, &c, |c| (c.a, c.write_a));
        assert_eq!(states[0].load(), BodyState::default());
        assert_eq!(states[1].load().v.x, 2.0);
        assert_eq!(states[1].load().flags, 0x7fc0_1234);
        assert_eq!(Turn::<F4>::gather(&view, &c, |c| c.a).dpx, F4([0.0, 2.0, 2.0, 0.0]));
    }

    #[test]
    fn local_push_uses_unchanged_positions_until_the_next_prepare() {
        let mut touch = Touch { normal: V2::new(0.6, 0.8), friction: 0.4, ..Touch::default() };
        touch.points[0].anchor_b = V2::new(0.3, -0.5);
        touch.points[1].anchor_b = V2::new(-0.2, 0.4);
        let soft = ContactSoftness { bias_rate: 8.0, mass_scale: 0.7, impulse_scale: 0.3 };
        let push = Solve::push(60.0, 1.0, soft, soft);
        for count in [1, 2] {
            let run = |reuse: bool| {
                let mut rig = Rig::new(BodyState::default(), touch, count, 4);
                let mut states = [LocalState::default(); 5];
                for (i, body) in states[1..].iter_mut().enumerate() {
                    body.place = F4([0.01 * i as f32, -0.03, 1.0, 0.004]);
                }
                let part = &mut rig.parts[0];
                run_local(Stage::Relax(&Solve::relax(60.0)), part, &mut states);
                assert!(part.relaxed);
                if !reuse {
                    part.relaxed = false;
                }
                for body in &mut states[1..] {
                    body.motion = F4([0.5, -1.0, -0.1, 0.0]);
                }
                run_local(Stage::WarmStart, part, &mut states);
                run_local(Stage::Solve(&push), part, &mut states);
                let sims = [BodySim { inv_mass: 1.0, ..BodySim::default() }; 5];
                part.prepare(&rig.states, &sims, &rig.contacts, &[0, 1, 2, -1]);
                assert!(!part.relaxed);
                assert_eq!(part.bundles[0].write_b, 7);
                for p in &part.points {
                    assert_eq!(p.max_n, F4::ZERO);
                    assert_eq!(p.n_mass.0[3], 0.0);
                }
                states.map(|s| s.motion.0.map(f32::to_bits))
            };
            assert_eq!(run(true), run(false));
        }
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
