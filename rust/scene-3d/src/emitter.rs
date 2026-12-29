use super::*;
const STEP: f32 = 1. / 60.;
const TILE: usize = 64;
impl Trust {
    pub fn particles(self) -> usize {
        match self {
            Self::Untrusted => 1000,
            Self::User => 4000,
            Self::App => 8000,
        }
    }
}
#[derive(Clone, Debug)]
pub struct Keys {
    times: Vec<f32>,
    segments: Vec<(V4, V4)>,
    small_times: [f32; 4],
    small_a: [V4; 5],
    small_b: [V4; 5],
}
impl Keys {
    pub fn new(data: &[(f32, V4)]) -> Option<Self> {
        let mut times = Vec::new();
        let mut segments = Vec::new();
        let mut last = 0.;
        let mut value = data.first()?.1;
        for (i, &(t, v)) in data.iter().take(16).enumerate() {
            let t = scalar(t.into(), 0.).clamp(0., 1.).max(last);
            let slope = if i > 0 && t > last {
                sub(v, value).map(|n| n / (t - last))
            } else {
                [0.; 4]
            };
            segments.push((sub(value, scale(slope, last)), slope));
            times.push(t);
            value = v;
            last = t
        }
        segments.push((value, [0.; 4]));
        let mut small_times = [f32::INFINITY; 4];
        let mut small_a = [[0.0; 4]; 5];
        let mut small_b = [[0.0; 4]; 5];
        if times.len() <= 4 {
            for (i, &t) in times.iter().enumerate() {
                small_times[i] = t;
            }
            for (i, &(a, b)) in segments.iter().enumerate() {
                small_a[i] = a;
                small_b[i] = b;
            }
        }
        Some(Self {
            times,
            segments,
            small_times,
            small_a,
            small_b,
        })
    }
    pub fn times(&self) -> &[f32] {
        &self.times
    }
    #[inline]
    pub fn at(&self, t: f32) -> V4 {
        let mut idx = 0usize;
        for &time in &self.times {
            idx += usize::from(time <= t);
        }
        let (a, b) = self.segments[idx];
        add(a, scale(b, t))
    }
    fn eval_scalar_slice(&self, ts: &[f32], out: &mut [f32]) {
        if self.times.len() <= 4 {
            let [t0, t1, t2, t3] = self.small_times;
            let [a0, a1, a2, a3, a4] = [
                self.small_a[0][0],
                self.small_a[1][0],
                self.small_a[2][0],
                self.small_a[3][0],
                self.small_a[4][0],
            ];
            let [b0, b1, b2, b3, b4] = [
                self.small_b[0][0],
                self.small_b[1][0],
                self.small_b[2][0],
                self.small_b[3][0],
                self.small_b[4][0],
            ];
            for (o, &t) in out.iter_mut().zip(ts) {
                let mut a = a0;
                let mut b = b0;
                if t0 <= t { a = a1; b = b1; }
                if t1 <= t { a = a2; b = b2; }
                if t2 <= t { a = a3; b = b3; }
                if t3 <= t { a = a4; b = b4; }
                *o = a + b * t;
            }
        } else {
            for (o, &t) in out.iter_mut().zip(ts) {
                *o = self.at(t)[0];
            }
        }
    }
    fn eval_color_slice(
        &self,
        ts: &[f32],
        r: &mut [f32],
        g: &mut [f32],
        b: &mut [f32],
        a: &mut [f32],
    ) {
        let len = ts.len().min(r.len()).min(g.len()).min(b.len()).min(a.len());
        let ts = &ts[..len];
        let (r, g, b, a) = (&mut r[..len], &mut g[..len], &mut b[..len], &mut a[..len]);
        if self.times.len() <= 4 {
            let [t0, t1, t2, t3] = self.small_times;
            let sa = self.small_a;
            let sb = self.small_b;
            for k in 0..len {
                let t = ts[k];
                let (mut ar, mut ag, mut ab, mut aa) = (sa[0][0], sa[0][1], sa[0][2], sa[0][3]);
                let (mut br, mut bg, mut bb, mut ba) = (sb[0][0], sb[0][1], sb[0][2], sb[0][3]);
                if t0 <= t {
                    (ar, ag, ab, aa) = (sa[1][0], sa[1][1], sa[1][2], sa[1][3]);
                    (br, bg, bb, ba) = (sb[1][0], sb[1][1], sb[1][2], sb[1][3]);
                }
                if t1 <= t {
                    (ar, ag, ab, aa) = (sa[2][0], sa[2][1], sa[2][2], sa[2][3]);
                    (br, bg, bb, ba) = (sb[2][0], sb[2][1], sb[2][2], sb[2][3]);
                }
                if t2 <= t {
                    (ar, ag, ab, aa) = (sa[3][0], sa[3][1], sa[3][2], sa[3][3]);
                    (br, bg, bb, ba) = (sb[3][0], sb[3][1], sb[3][2], sb[3][3]);
                }
                if t3 <= t {
                    (ar, ag, ab, aa) = (sa[4][0], sa[4][1], sa[4][2], sa[4][3]);
                    (br, bg, bb, ba) = (sb[4][0], sb[4][1], sb[4][2], sb[4][3]);
                }
                r[k] *= ar + br * t;
                g[k] *= ag + bg * t;
                b[k] *= ab + bb * t;
                a[k] *= aa + ba * t;
            }
        } else {
            for k in 0..len {
                let c = self.at(ts[k]);
                r[k] *= c[0];
                g[k] *= c[1];
                b[k] *= c[2];
                a[k] *= c[3];
            }
        }
    }
}
#[derive(Debug, Clone, Copy)]
pub struct Field {
    at: V,
    axis: Option<V>,
    strength: f32,
    half: Option<V>,
}
impl Field {
    pub fn new(kind: &str, at: V, axis: V, strength: f32, size: Option<V>) -> Option<Self> {
        let axis = match kind {
            "radial" => None,
            "vortex" => Some(if length(axis) > 1e-4 {
                normalized(axis)
            } else {
                [0., 1., 0.]
            }),
            _ => return None,
        };
        Some(Self {
            at,
            axis,
            strength: scalar(strength.into(), 1.).clamp(-10000., 10000.),
            half: size.map(|v| scale(v.map(f32::abs), 0.5)),
        })
    }
    pub fn acceleration(self, p: V) -> V {
        let d = sub(p, self.at);
        if self
            .half
            .is_some_and(|h| d.iter().zip(h).any(|(n, m)| n.abs() > m))
        {
            return [0.; 3];
        }
        if let Some(axis) = self.axis {
            let v = cross(axis, d);
            let l = length(v);
            if l > 1e-6 {
                scale(v, self.strength * length(d) / l)
            } else {
                [0.; 3]
            }
        } else {
            let q = dot(d, d).max(0.01);
            scale(d, self.strength / (q * q.sqrt()))
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn write_slice(
        self,
        gx: f32,
        gy: f32,
        gz: f32,
        px: &[f32],
        py: &[f32],
        pz: &[f32],
        ax: &mut [f32],
        ay: &mut [f32],
        az: &mut [f32],
    ) {
        let len = px
            .len()
            .min(py.len())
            .min(pz.len())
            .min(ax.len())
            .min(ay.len())
            .min(az.len());
        let (px, py, pz) = (&px[..len], &py[..len], &pz[..len]);
        let (ax, ay, az) = (&mut ax[..len], &mut ay[..len], &mut az[..len]);
        let [atx, aty, atz] = self.at;
        let strength = self.strength;
        match (self.axis, self.half) {
            (None, None) => {
                for k in 0..len {
                    let dx = px[k] - atx;
                    let dy = py[k] - aty;
                    let dz = pz[k] - atz;
                    let q = (dx * dx + dy * dy + dz * dz).max(0.01);
                    let s = strength / (q * q.sqrt());
                    ax[k] = gx + dx * s;
                    ay[k] = gy + dy * s;
                    az[k] = gz + dz * s;
                }
            }
            (None, Some([hx, hy, hz])) => {
                for k in 0..len {
                    let dx = px[k] - atx;
                    let dy = py[k] - aty;
                    let dz = pz[k] - atz;
                    let inside = (dx.abs() <= hx) & (dy.abs() <= hy) & (dz.abs() <= hz);
                    let q = (dx * dx + dy * dy + dz * dz).max(0.01);
                    let s = strength / (q * q.sqrt());
                    let m = 0u32.wrapping_sub(u32::from(inside));
                    ax[k] = gx + f32::from_bits((dx * s).to_bits() & m);
                    ay[k] = gy + f32::from_bits((dy * s).to_bits() & m);
                    az[k] = gz + f32::from_bits((dz * s).to_bits() & m);
                }
            }
            (Some([ux, uy, uz]), None) => {
                for k in 0..len {
                    let dx = px[k] - atx;
                    let dy = py[k] - aty;
                    let dz = pz[k] - atz;
                    let vx = uy * dz - uz * dy;
                    let vy = uz * dx - ux * dz;
                    let vz = ux * dy - uy * dx;
                    let l = (vx * vx + vy * vy + vz * vz).sqrt();
                    let m = 0u32.wrapping_sub(u32::from(l > 1e-6));
                    let safe_l = f32::from_bits((l.to_bits() & m) | (0x3f80_0000 & !m));
                    let s = strength * (dx * dx + dy * dy + dz * dz).sqrt() / safe_l;
                    ax[k] = gx + f32::from_bits((vx * s).to_bits() & m);
                    ay[k] = gy + f32::from_bits((vy * s).to_bits() & m);
                    az[k] = gz + f32::from_bits((vz * s).to_bits() & m);
                }
            }
            (Some([ux, uy, uz]), Some([hx, hy, hz])) => {
                for k in 0..len {
                    let dx = px[k] - atx;
                    let dy = py[k] - aty;
                    let dz = pz[k] - atz;
                    let inside = (dx.abs() <= hx) & (dy.abs() <= hy) & (dz.abs() <= hz);
                    let vx = uy * dz - uz * dy;
                    let vy = uz * dx - ux * dz;
                    let vz = ux * dy - uy * dx;
                    let l = (vx * vx + vy * vy + vz * vz).sqrt();
                    let m = 0u32.wrapping_sub(u32::from(inside & (l > 1e-6)));
                    let safe_l = f32::from_bits((l.to_bits() & m) | (0x3f80_0000 & !m));
                    let s = strength * (dx * dx + dy * dy + dz * dz).sqrt() / safe_l;
                    ax[k] = gx + f32::from_bits((vx * s).to_bits() & m);
                    ay[k] = gy + f32::from_bits((vy * s).to_bits() & m);
                    az[k] = gz + f32::from_bits((vz * s).to_bits() & m);
                }
            }
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn apply_velocity(
        self,
        gx: f32,
        gy: f32,
        gz: f32,
        dt: f32,
        px: &[f32],
        py: &[f32],
        pz: &[f32],
        vx: &mut [f32],
        vy: &mut [f32],
        vz: &mut [f32],
    ) {
        let len = px
            .len()
            .min(py.len())
            .min(pz.len())
            .min(vx.len())
            .min(vy.len())
            .min(vz.len());
        let (px, py, pz) = (&px[..len], &py[..len], &pz[..len]);
        let (vx, vy, vz) = (&mut vx[..len], &mut vy[..len], &mut vz[..len]);
        let [atx, aty, atz] = self.at;
        let strength = self.strength;
        match (self.axis, self.half) {
            (None, None) => {
                for k in 0..len {
                    let dx = px[k] - atx;
                    let dy = py[k] - aty;
                    let dz = pz[k] - atz;
                    let q = (dx * dx + dy * dy + dz * dz).max(0.01);
                    let s = strength / (q * q.sqrt());
                    vx[k] += (gx + dx * s) * dt;
                    vy[k] += (gy + dy * s) * dt;
                    vz[k] += (gz + dz * s) * dt;
                }
            }
            (None, Some([hx, hy, hz])) => {
                for k in 0..len {
                    let dx = px[k] - atx;
                    let dy = py[k] - aty;
                    let dz = pz[k] - atz;
                    let inside = (dx.abs() <= hx) & (dy.abs() <= hy) & (dz.abs() <= hz);
                    let q = (dx * dx + dy * dy + dz * dz).max(0.01);
                    let s = strength / (q * q.sqrt());
                    let m = 0u32.wrapping_sub(u32::from(inside));
                    vx[k] += (gx + f32::from_bits((dx * s).to_bits() & m)) * dt;
                    vy[k] += (gy + f32::from_bits((dy * s).to_bits() & m)) * dt;
                    vz[k] += (gz + f32::from_bits((dz * s).to_bits() & m)) * dt;
                }
            }
            (Some([ux, uy, uz]), None) => {
                for k in 0..len {
                    let dx = px[k] - atx;
                    let dy = py[k] - aty;
                    let dz = pz[k] - atz;
                    let rx = uy * dz - uz * dy;
                    let ry = uz * dx - ux * dz;
                    let rz = ux * dy - uy * dx;
                    let l = (rx * rx + ry * ry + rz * rz).sqrt();
                    let m = 0u32.wrapping_sub(u32::from(l > 1e-6));
                    let safe_l = f32::from_bits((l.to_bits() & m) | (0x3f80_0000 & !m));
                    let s = strength * (dx * dx + dy * dy + dz * dz).sqrt() / safe_l;
                    vx[k] += (gx + f32::from_bits((rx * s).to_bits() & m)) * dt;
                    vy[k] += (gy + f32::from_bits((ry * s).to_bits() & m)) * dt;
                    vz[k] += (gz + f32::from_bits((rz * s).to_bits() & m)) * dt;
                }
            }
            (Some([ux, uy, uz]), Some([hx, hy, hz])) => {
                for k in 0..len {
                    let dx = px[k] - atx;
                    let dy = py[k] - aty;
                    let dz = pz[k] - atz;
                    let inside = (dx.abs() <= hx) & (dy.abs() <= hy) & (dz.abs() <= hz);
                    let rx = uy * dz - uz * dy;
                    let ry = uz * dx - ux * dz;
                    let rz = ux * dy - uy * dx;
                    let l = (rx * rx + ry * ry + rz * rz).sqrt();
                    let m = 0u32.wrapping_sub(u32::from(inside & (l > 1e-6)));
                    let safe_l = f32::from_bits((l.to_bits() & m) | (0x3f80_0000 & !m));
                    let s = strength * (dx * dx + dy * dy + dz * dz).sqrt() / safe_l;
                    vx[k] += (gx + f32::from_bits((rx * s).to_bits() & m)) * dt;
                    vy[k] += (gy + f32::from_bits((ry * s).to_bits() & m)) * dt;
                    vz[k] += (gz + f32::from_bits((rz * s).to_bits() & m)) * dt;
                }
            }
        }
    }
    fn accumulate_slice(
        self,
        px: &[f32],
        py: &[f32],
        pz: &[f32],
        ax: &mut [f32],
        ay: &mut [f32],
        az: &mut [f32],
    ) {
        let len = px
            .len()
            .min(py.len())
            .min(pz.len())
            .min(ax.len())
            .min(ay.len())
            .min(az.len());
        let (px, py, pz) = (&px[..len], &py[..len], &pz[..len]);
        let (ax, ay, az) = (&mut ax[..len], &mut ay[..len], &mut az[..len]);
        let [atx, aty, atz] = self.at;
        let strength = self.strength;
        match (self.axis, self.half) {
            (None, None) => {
                for k in 0..len {
                    let dx = px[k] - atx;
                    let dy = py[k] - aty;
                    let dz = pz[k] - atz;
                    let q = (dx * dx + dy * dy + dz * dz).max(0.01);
                    let s = strength / (q * q.sqrt());
                    ax[k] += dx * s;
                    ay[k] += dy * s;
                    az[k] += dz * s;
                }
            }
            (None, Some([hx, hy, hz])) => {
                let mut any_inside = false;
                for k in 0..len {
                    let dx = px[k] - atx;
                    let dy = py[k] - aty;
                    let dz = pz[k] - atz;
                    any_inside |= (dx.abs() <= hx) & (dy.abs() <= hy) & (dz.abs() <= hz);
                }
                if !any_inside {
                    return;
                }
                for k in 0..len {
                    let dx = px[k] - atx;
                    let dy = py[k] - aty;
                    let dz = pz[k] - atz;
                    let inside = (dx.abs() <= hx) & (dy.abs() <= hy) & (dz.abs() <= hz);
                    let q = (dx * dx + dy * dy + dz * dz).max(0.01);
                    let s = strength / (q * q.sqrt());
                    let m = 0u32.wrapping_sub(u32::from(inside));
                    ax[k] += f32::from_bits((dx * s).to_bits() & m);
                    ay[k] += f32::from_bits((dy * s).to_bits() & m);
                    az[k] += f32::from_bits((dz * s).to_bits() & m);
                }
            }
            (Some([ux, uy, uz]), None) => {
                for k in 0..len {
                    let dx = px[k] - atx;
                    let dy = py[k] - aty;
                    let dz = pz[k] - atz;
                    let vx = uy * dz - uz * dy;
                    let vy = uz * dx - ux * dz;
                    let vz = ux * dy - uy * dx;
                    let l = (vx * vx + vy * vy + vz * vz).sqrt();
                    let m = 0u32.wrapping_sub(u32::from(l > 1e-6));
                    let safe_l = f32::from_bits((l.to_bits() & m) | (0x3f80_0000 & !m));
                    let s = strength * (dx * dx + dy * dy + dz * dz).sqrt() / safe_l;
                    ax[k] += f32::from_bits((vx * s).to_bits() & m);
                    ay[k] += f32::from_bits((vy * s).to_bits() & m);
                    az[k] += f32::from_bits((vz * s).to_bits() & m);
                }
            }
            (Some([ux, uy, uz]), Some([hx, hy, hz])) => {
                let mut any_inside = false;
                for k in 0..len {
                    let dx = px[k] - atx;
                    let dy = py[k] - aty;
                    let dz = pz[k] - atz;
                    any_inside |= (dx.abs() <= hx) & (dy.abs() <= hy) & (dz.abs() <= hz);
                }
                if !any_inside {
                    return;
                }
                for k in 0..len {
                    let dx = px[k] - atx;
                    let dy = py[k] - aty;
                    let dz = pz[k] - atz;
                    let inside = (dx.abs() <= hx) & (dy.abs() <= hy) & (dz.abs() <= hz);
                    let vx = uy * dz - uz * dy;
                    let vy = uz * dx - ux * dz;
                    let vz = ux * dy - uy * dx;
                    let l = (vx * vx + vy * vy + vz * vz).sqrt();
                    let m = 0u32.wrapping_sub(u32::from(inside & (l > 1e-6)));
                    let safe_l = f32::from_bits((l.to_bits() & m) | (0x3f80_0000 & !m));
                    let s = strength * (dx * dx + dy * dy + dz * dz).sqrt() / safe_l;
                    ax[k] += f32::from_bits((vx * s).to_bits() & m);
                    ay[k] += f32::from_bits((vy * s).to_bits() & m);
                    az[k] += f32::from_bits((vz * s).to_bits() & m);
                }
            }
        }
    }
}
#[derive(Clone, Debug)]
pub struct EmitterSpec {
    pub image: String,
    pub frames: [i32; 2],
    pub fps: f32,
    pub rate: f32,
    pub life: [f32; 2],
    pub velocity: [f32; 2],
    pub direction: Option<V>,
    pub across: Option<[V; 2]>,
    pub spread: f32,
    pub area: V,
    pub volume: bool,
    pub gravity: V,
    pub fields: Vec<Field>,
    pub size: [f32; 2],
    pub color: u32,
    pub variation: V4,
    pub size_curve: Option<Keys>,
    pub color_curve: Option<Keys>,
    pub opacity_curve: Option<Keys>,
    pub intensity: [f32; 2],
    pub angle: [f32; 2],
    pub stretch: f32,
    pub facing: Option<V>,
    pub additive: bool,
    pub warm_up: f32,
    pub speed: f32,
    pub seed: u32,
}
impl Default for EmitterSpec {
    fn default() -> Self {
        Self {
            image: String::new(),
            frames: [1; 2],
            fps: 0.,
            rate: 10.,
            life: [1.; 2],
            velocity: [1.; 2],
            direction: Some([0., 1., 0.]),
            across: None,
            spread: 0.,
            area: [0.; 3],
            volume: false,
            gravity: [0.; 3],
            fields: vec![],
            size: [0.1; 2],
            color: u32::MAX,
            variation: [0.; 4],
            size_curve: None,
            opacity_curve: None,
            color_curve: None,
            intensity: [1.; 2],
            angle: [0.; 2],
            stretch: 0.,
            facing: None,
            additive: false,
            warm_up: 0.,
            speed: 1.,
            seed: 1,
        }
    }
}
fn bounded(x: f32, default: f32, min: f32, max: f32) -> f32 {
    scalar(x.into(), default).clamp(min, max)
}
#[inline(always)]
fn rem_cells(v: f32, cells: f32) -> f32 {
    if v >= 0.0 && v < 8_388_608.0 {
        let mut q = (v / cells).floor();
        if q * cells > v {
            q -= 1.0;
        }
        v - q * cells
    } else {
        v % cells
    }
}
impl EmitterSpec {
    fn admitted(&self) -> Self {
        let mut s = Self {
            image: self.image.chars().take(200).collect(),
            fields: self.fields.iter().take(4).copied().collect(),
            frames: self.frames,
            fps: self.fps,
            rate: self.rate,
            life: self.life,
            velocity: self.velocity,
            direction: self.direction,
            across: self.across,
            spread: self.spread,
            area: self.area,
            volume: self.volume,
            gravity: self.gravity,
            size: self.size,
            color: self.color,
            variation: self.variation,
            size_curve: self.size_curve.clone(),
            color_curve: self.color_curve.clone(),
            opacity_curve: self.opacity_curve.clone(),
            intensity: self.intensity,
            angle: self.angle,
            stretch: self.stretch,
            facing: self.facing,
            additive: self.additive,
            warm_up: self.warm_up,
            speed: self.speed,
            seed: self.seed,
        };
        s.frames = s.frames.map(|v| v.clamp(1, 64));
        s.fps = bounded(s.fps, 0., 0., 120.);
        s.rate = bounded(s.rate, 10., 0., 10000.);
        s.life = s.life.map(|x| bounded(x, 1., 0.02, 60.));
        s.velocity = s.velocity.map(|x| bounded(x, 1., -1000., 1000.));
        s.direction = s.direction.map(|v| v.map(|x| bounded(x, 0., -100., 100.)));
        s.spread = bounded(s.spread, 0., 0., 180.) * PI / 180.;
        s.area = s.area.map(|x| bounded(x.abs(), 0., 0., 1000.));
        s.gravity = s.gravity.map(|x| bounded(x, 0., -100., 100.));
        s.size = s.size.map(|x| bounded(x, 0.1, 0., 100.));
        s.intensity = s.intensity.map(|x| bounded(x, 1., 0., 100.));
        s.angle = s.angle.map(|x| bounded(x, 0., -3600., 3600.) * (PI / 180.));
        for range in [
            &mut s.life,
            &mut s.velocity,
            &mut s.size,
            &mut s.intensity,
            &mut s.angle,
        ] {
            if range[0] > range[1] {
                range.swap(0, 1)
            }
        }
        s.stretch = bounded(s.stretch, 0., 0., 10.);
        s.facing = s.facing.filter(|v| length(*v) > 1e-4).map(normalized);
        s.warm_up = bounded(s.warm_up, 0., 0., 30.);
        s.speed = bounded(s.speed, 1., 0., 20.);
        s
    }
    pub fn instance(&self, p: Particle) -> Instance {
        let t = p.age / p.life;
        let mut color = p.color;
        if let Some(c) = &self.color_curve {
            color = mul(color, c.at(t))
        }
        if let Some(c) = &self.opacity_curve {
            color[3] *= c.at(t)[0]
        }
        color[3] = color[3].clamp(0., 1.);
        let mut place = point(p.position);
        place[3] = (p.size * self.size_curve.as_ref().map_or(1., |c| c.at(t)[0])).max(0.);
        let mut motion = point(scale(p.velocity, self.stretch));
        motion[3] = p.angle;
        let [x, y] = self.frames.map(|i| i.clamp(1, 64) as f32);
        let cells = x * y;
        let frame = if cells > 1. {
            rem_cells(p.age * self.fps, cells)
        } else {
            0.
        };
        Instance {
            place,
            motion,
            color,
            extra: [frame, x, y, 0.],
        }
    }
}
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Instance {
    pub place: V4,
    pub motion: V4,
    pub color: V4,
    pub extra: V4,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Particle {
    pub position: V,
    pub velocity: V,
    pub color: V4,
    pub age: f32,
    pub life: f32,
    pub size: f32,
    pub angle: f32,
}
#[derive(Clone, Copy)]
struct Style {
    color: V4,
    size: f32,
    angle: f32,
}
struct Random(u64);
impl Random {
    fn new(seed: u32) -> Self {
        Self(
            (seed as u64)
                .wrapping_mul(0x9e3779b97f4a7c15)
                .wrapping_add(0x2545f4914f6cdd1d),
        )
    }
    #[inline(always)]
    fn unit(&mut self) -> f32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((((self.0 >> 33) ^ (self.0 >> 14)) as u32) >> 8) as f32 / 16777216.
    }
    #[inline(always)]
    fn range(&mut self, [a, b]: [f32; 2]) -> f32 {
        if a == b { a } else { a + (b - a) * self.unit() }
    }
    #[inline(always)]
    fn offset<const N: usize>(&mut self) -> [f32; N] {
        std::array::from_fn(|_| self.unit() - 0.5)
    }
}
pub fn varied([r, g, b, a]: V4, delta: V4) -> V4 {
    if delta == [0.; 4] {
        return [r, g, b, a];
    }
    let high = r.max(g).max(b);
    let range = high - r.min(g).min(b);
    let h = if range <= 0. {
        0.
    } else if high == r {
        (g - b) / range
    } else if high == g {
        2. + (b - r) / range
    } else {
        4. + (r - g) / range
    };
    let h = h / 6. + delta[0];
    let h = h - h.floor();
    let s = ((if high > 0. { range / high } else { 0. }) + delta[1]).clamp(0., 1.);
    let v = (high + delta[2]).max(0.);
    let channel = |n: f32| {
        let x = n + h * 6.;
        let k = if x >= 0. && x < 12. {
            if x >= 6. { x - 6. } else { x }
        } else {
            x % 6.
        };
        v - v * s * k.min(4. - k).clamp(0., 1.)
    };
    [
        channel(5.),
        channel(3.),
        channel(1.),
        (a + delta[3]).clamp(0., 1.),
    ]
}
fn basis(d: V) -> [V; 2] {
    let l = length(d);
    if l <= 1e-6 {
        return [[0.; 3]; 2];
    }
    let n = d.map(|x| x / l);
    let a = normalized(cross(
        if n[1].abs() < 0.9 {
            [0., 1., 0.]
        } else {
            [1., 0., 0.]
        },
        n,
    ));
    [scale(a, l), scale(cross(n, a), l)]
}
#[derive(Default)]
struct Particles {
    px: Vec<f32>,
    py: Vec<f32>,
    pz: Vec<f32>,
    vx: Vec<f32>,
    vy: Vec<f32>,
    vz: Vec<f32>,
    age: Vec<f32>,
    life: Vec<f32>,
    style: Vec<Style>,
}
impl Particles {
    fn len(&self) -> usize {
        self.px.len()
    }
    fn clear(&mut self) {
        self.px.clear();
        self.py.clear();
        self.pz.clear();
        self.vx.clear();
        self.vy.clear();
        self.vz.clear();
        self.age.clear();
        self.life.clear();
        self.style.clear();
    }
    fn truncate(&mut self, len: usize) {
        self.px.truncate(len);
        self.py.truncate(len);
        self.pz.truncate(len);
        self.vx.truncate(len);
        self.vy.truncate(len);
        self.vz.truncate(len);
        self.age.truncate(len);
        self.life.truncate(len);
        self.style.truncate(len);
    }
    fn reserve(&mut self, additional: usize) {
        self.px.reserve(additional);
        self.py.reserve(additional);
        self.pz.reserve(additional);
        self.vx.reserve(additional);
        self.vy.reserve(additional);
        self.vz.reserve(additional);
        self.age.reserve(additional);
        self.life.reserve(additional);
        self.style.reserve(additional);
    }
    fn push(&mut self, p: Particle) {
        self.px.push(p.position[0]);
        self.py.push(p.position[1]);
        self.pz.push(p.position[2]);
        self.vx.push(p.velocity[0]);
        self.vy.push(p.velocity[1]);
        self.vz.push(p.velocity[2]);
        self.age.push(p.age);
        self.life.push(p.life);
        self.style.push(Style {
            color: p.color,
            size: p.size,
            angle: p.angle,
        });
    }
    fn get(&self, i: usize) -> Particle {
        let s = self.style[i];
        Particle {
            position: [self.px[i], self.py[i], self.pz[i]],
            velocity: [self.vx[i], self.vy[i], self.vz[i]],
            color: s.color,
            age: self.age[i],
            life: self.life[i],
            size: s.size,
            angle: s.angle,
        }
    }
    fn retain_live(&mut self, _runs: &mut Vec<(usize, usize)>) {
        const BLOCK: usize = 64;
        let n = self.len();
        let mut live_tail = n;
        while live_tail >= BLOCK {
            let mut all_alive = true;
            for i in live_tail - BLOCK..live_tail {
                all_alive &= self.age[i] < self.life[i];
            }
            if !all_alive {
                break;
            }
            live_tail -= BLOCK;
        }
        while live_tail > 0 && self.age[live_tail - 1] < self.life[live_tail - 1] {
            live_tail -= 1;
        }
        if live_tail == 0 {
            return;
        }
        let mut write = 0usize;
        for read in 0..live_tail {
            if self.age[read] < self.life[read] {
                if write != read {
                    self.px[write] = self.px[read];
                    self.py[write] = self.py[read];
                    self.pz[write] = self.pz[read];
                    self.vx[write] = self.vx[read];
                    self.vy[write] = self.vy[read];
                    self.vz[write] = self.vz[read];
                    self.age[write] = self.age[read];
                    self.life[write] = self.life[read];
                    self.style[write] = self.style[read];
                }
                write += 1;
            }
        }
        if live_tail < n && write != live_tail {
            self.px.copy_within(live_tail..n, write);
            self.py.copy_within(live_tail..n, write);
            self.pz.copy_within(live_tail..n, write);
            self.vx.copy_within(live_tail..n, write);
            self.vy.copy_within(live_tail..n, write);
            self.vz.copy_within(live_tail..n, write);
            self.age.copy_within(live_tail..n, write);
            self.life.copy_within(live_tail..n, write);
            self.style.copy_within(live_tail..n, write);
        }
        let len = write + (n - live_tail);
        self.px.truncate(len);
        self.py.truncate(len);
        self.pz.truncate(len);
        self.vx.truncate(len);
        self.vy.truncate(len);
        self.vz.truncate(len);
        self.age.truncate(len);
        self.life.truncate(len);
        self.style.truncate(len);
    }
}
pub struct Emitter {
    spec: EmitterSpec,
    particles: Particles,
    runs: Vec<(usize, usize)>,
    random: Random,
    due: f32,
    warmed: bool,
    base: V4,
    axes: [V; 2],
    spread_drop: f32,
}
impl Emitter {
    pub fn new(s: &EmitterSpec) -> Self {
        let spec = s.admitted();
        let axes = spec
            .across
            .or_else(|| spec.direction.map(basis))
            .unwrap_or_default();
        let spread_drop = 1. - spec.spread.cos();
        Self {
            random: Random::new(spec.seed),
            base: linear(spec.color),
            axes,
            spread_drop,
            spec,
            particles: Particles::default(),
            runs: Vec::new(),
            due: 0.,
            warmed: false,
        }
    }
    pub fn spec(&self) -> &EmitterSpec {
        &self.spec
    }
    pub fn len(&self) -> usize {
        self.particles.len()
    }
    pub fn is_empty(&self) -> bool {
        self.particles.len() == 0
    }
    pub fn particle(&self, i: usize) -> Particle {
        self.particles.get(i)
    }
    pub fn particles(&self) -> Vec<Particle> {
        (0..self.particles.len()).map(|i| self.particles.get(i)).collect()
    }
    pub fn active(&self) -> bool {
        self.spec.speed > 0. && (self.spec.rate > 0. || self.particles.len() > 0)
    }
    pub fn update(&mut self, s: &EmitterSpec) {
        let mut new = Self::new(s);
        if self.spec.seed == s.seed {
            new.warmed = self.warmed;
            new.due = self.due;
            new.random.0 = self.random.0
        } else {
            self.particles.clear()
        }
        new.particles = std::mem::take(&mut self.particles);
        new.runs = std::mem::take(&mut self.runs);
        *self = new
    }
    pub fn advance(&mut self, dt: f32, world: Matrix, budget: usize) {
        let budget = budget.min(8000);
        self.particles.truncate(budget);
        if !self.warmed {
            self.warmed = true;
            for _ in 0..(self.spec.warm_up / STEP).round() as usize {
                self.step(STEP * self.spec.speed, world, budget)
            }
        }
        if dt > 0. && dt.is_finite() {
            let dt = dt.min(1.);
            let steps = (dt / STEP - 0.01).ceil().max(1.);
            for _ in 0..steps as usize {
                self.step(dt / steps * self.spec.speed, world, budget)
            }
        }
    }
    pub fn instances_into(&self, out: &mut Vec<Instance>) {
        let n = self.particles.len();
        out.clear();
        out.reserve(n);
        self.for_each_instance(|item| out.push(item));
    }
    pub fn write_instances(&self, output: &mut [Instance]) -> bool {
        if output.len() != self.len() {
            return false;
        }
        let mut places = output.iter_mut();
        self.for_each_instance(|item| {
            if let Some(place) = places.next() {
                *place = item;
            }
        });
        places.len() == 0
    }
    fn for_each_instance(&self, mut write: impl FnMut(Instance)) {
        let n = self.len();
        let s = &self.spec;
        let [fx, fy] = s.frames.map(|i| i.clamp(1, 64) as f32);
        let cells = fx * fy;
        let animate = cells > 1.;
        let fps = s.fps;
        let stretch = s.stretch;
        let p = &self.particles;
        let (px, py, pz) = (&p.px[..n], &p.py[..n], &p.pz[..n]);
        let (vx, vy, vz) = (&p.vx[..n], &p.vy[..n], &p.vz[..n]);
        let (age, life) = (&p.age[..n], &p.life[..n]);
        let style = &p.style[..n];

        if !animate && s.color_curve.is_none() && s.opacity_curve.is_none() && s.size_curve.is_none() {
            for k in 0..n {
                let mut color = style[k].color;
                color[3] = color[3].clamp(0., 1.);
                write(Instance {
                    place: [px[k], py[k], pz[k], style[k].size.max(0.)],
                    motion: [vx[k] * stretch, vy[k] * stretch, vz[k] * stretch, style[k].angle],
                    color,
                    extra: [0., fx, fy, 0.],
                });
            }
            return;
        }

        let mut ts = [0.0f32; TILE];
        let mut r = [0.0f32; TILE];
        let mut g = [0.0f32; TILE];
        let mut b = [0.0f32; TILE];
        let mut a = [0.0f32; TILE];
        let mut sz = [0.0f32; TILE];
        let mut op = [0.0f32; TILE];
        let mut fr = [0.0f32; TILE];
        let mut base = 0usize;
        while base < n {
            let len = (n - base).min(TILE);
            let ages = &age[base..base + len];
            let lifes = &life[base..base + len];
            let styles = &style[base..base + len];
            for k in 0..len {
                ts[k] = ages[k] / lifes[k];
            }
            for k in 0..len {
                let st = styles[k];
                r[k] = st.color[0];
                g[k] = st.color[1];
                b[k] = st.color[2];
                a[k] = st.color[3];
            }
            if let Some(c) = &s.color_curve {
                c.eval_color_slice(&ts[..len], &mut r[..len], &mut g[..len], &mut b[..len], &mut a[..len]);
            }
            if let Some(c) = &s.opacity_curve {
                c.eval_scalar_slice(&ts[..len], &mut op[..len]);
                for k in 0..len {
                    a[k] *= op[k];
                }
            }
            for k in 0..len {
                a[k] = a[k].clamp(0., 1.);
            }
            if let Some(c) = &s.size_curve {
                c.eval_scalar_slice(&ts[..len], &mut sz[..len]);
                for k in 0..len {
                    sz[k] = (styles[k].size * sz[k]).max(0.);
                }
            } else {
                for k in 0..len {
                    sz[k] = styles[k].size.max(0.);
                }
            }
            if animate {
                let mut fast = true;
                for k in 0..len {
                    let v = ages[k] * fps;
                    fr[k] = v;
                    fast &= (v >= 0.0) & (v < 8_388_608.0);
                }
                if fast {
                    for k in 0..len {
                        let v = fr[k];
                        let q = (v / cells).floor();
                        let q = if q * cells > v { q - 1.0 } else { q };
                        fr[k] = v - q * cells;
                    }
                } else {
                    for k in 0..len {
                        fr[k] = rem_cells(fr[k], cells);
                    }
                }
            } else {
                for k in 0..len {
                    fr[k] = 0.0;
                }
            }
            let (pxt, pyt, pzt) = (&px[base..base + len], &py[base..base + len], &pz[base..base + len]);
            let (vxt, vyt, vzt) = (&vx[base..base + len], &vy[base..base + len], &vz[base..base + len]);
            for k in 0..len {
                write(Instance {
                    place: [pxt[k], pyt[k], pzt[k], sz[k]],
                    motion: [vxt[k] * stretch, vyt[k] * stretch, vzt[k] * stretch, styles[k].angle],
                    color: [r[k], g[k], b[k], a[k]],
                    extra: [fr[k], fx, fy, 0.],
                });
            }
            base += len;
        }
    }
    fn step(&mut self, dt: f32, world: Matrix, budget: usize) {
        if dt <= 0. {
            return;
        }
        let n = self.particles.len();
        if n > 0 {
            let p = &mut self.particles;
            let (px, py, pz) = (&mut p.px[..n], &mut p.py[..n], &mut p.pz[..n]);
            let (vx, vy, vz) = (&p.vx[..n], &p.vy[..n], &p.vz[..n]);
            let age = &mut p.age[..n];
            for i in 0..n {
                px[i] += vx[i] * dt;
                py[i] += vy[i] * dt;
                pz[i] += vz[i] * dt;
                age[i] += dt;
            }
            p.retain_live(&mut self.runs);
            let kept = self.particles.len();
            let s = &self.spec;
            let [gx, gy, gz] = s.gravity;
            if kept > 0 && (s.gravity != [0.; 3] || !s.fields.is_empty()) {
                let p = &mut self.particles;
                let (px, py, pz) = (&p.px[..kept], &p.py[..kept], &p.pz[..kept]);
                let (vx, vy, vz) = (&mut p.vx[..kept], &mut p.vy[..kept], &mut p.vz[..kept]);
                if s.fields.is_empty() {
                    let (dx, dy, dz) = (gx * dt, gy * dt, gz * dt);
                    for k in 0..kept {
                        vx[k] += dx;
                        vy[k] += dy;
                        vz[k] += dz;
                    }
                } else if let [field] = s.fields.as_slice() {
                    field.apply_velocity(
                        gx,
                        gy,
                        gz,
                        dt,
                        &px[..kept],
                        &py[..kept],
                        &pz[..kept],
                        &mut vx[..kept],
                        &mut vy[..kept],
                        &mut vz[..kept],
                    );
                } else {
                    const CHUNK: usize = 64;
                    let mut ax = [0.0_f32; CHUNK];
                    let mut ay = [0.0_f32; CHUNK];
                    let mut az = [0.0_f32; CHUNK];
                    let (&first, rest) = s.fields.split_first().unwrap();
                    let mut offset = 0usize;
                    while offset < kept {
                        let len = (kept - offset).min(CHUNK);
                        let (ax_s, ay_s, az_s) = (&mut ax[..len], &mut ay[..len], &mut az[..len]);
                        let (px_s, py_s, pz_s) = (
                            &px[offset..offset + len],
                            &py[offset..offset + len],
                            &pz[offset..offset + len],
                        );
                        first.write_slice(gx, gy, gz, px_s, py_s, pz_s, ax_s, ay_s, az_s);
                        for &field in rest {
                            field.accumulate_slice(px_s, py_s, pz_s, ax_s, ay_s, az_s);
                        }
                        let (vx_s, vy_s, vz_s) = (
                            &mut vx[offset..offset + len],
                            &mut vy[offset..offset + len],
                            &mut vz[offset..offset + len],
                        );
                        for k in 0..len {
                            vx_s[k] += ax_s[k] * dt;
                            vy_s[k] += ay_s[k] * dt;
                            vz_s[k] += az_s[k] * dt;
                        }
                        offset += len;
                    }
                }
            }
        }
        self.due += self.spec.rate * dt;
        let births = self.due as usize;
        self.due -= births as f32;
        let count = births.min(budget.saturating_sub(self.particles.len()));
        if count > 0 {
            self.particles.reserve(count);
            let inv_rate = self.spec.rate.max(1e-3);
            for k in 0..count {
                let mut p = self.born(world);
                let d = ((self.due + (births - 1 - k) as f32) / inv_rate).min(dt);
                p.position = add(p.position, scale(p.velocity, d));
                p.age += d;
                self.particles.push(p);
            }
        }
    }
    fn born(&mut self, world: Matrix) -> Particle {
        let s = &self.spec;
        let r = &mut self.random;
        let speed = r.range(s.velocity);
        let v = if let Some(d) = s.direction {
            let rise = 1. - r.unit() * self.spread_drop;
            let turn = r.unit() * 2. * PI;
            let [a, b] = self.axes;
            let out = (1. - rise * rise).max(0.).sqrt();
            scale(
                add(
                    scale(d, rise),
                    scale(add(scale(a, turn.cos()), scale(b, turn.sin())), out),
                ),
                speed,
            )
        } else {
            let x = scale(r.offset::<3>(), 2.);
            let l = (1. + dot(x, x)).sqrt();
            scale(x.map(|n| n / l), speed)
        };
        let [x, y, z] = s.area;
        let mut pos = mul(r.offset(), s.area);
        if !s.volume && x.min(y).min(z) > 0. {
            let pick = r.unit() * (y * z + x * z + x * y);
            let side = if r.unit() < 0.5 { -0.5 } else { 0.5 };
            let i = if pick < y * z {
                0
            } else if pick < y * z + x * z {
                1
            } else {
                2
            };
            pos[i] = s.area[i] * side;
        }
        let position = xyz(transform(world, point(pos)));
        let velocity = xyz(transform(world, [v[0], v[1], v[2], 0.]));
        let c = varied(self.base, mul(s.variation, r.offset()));
        let life = r.range(s.life);
        let size = r.range(s.size);
        let i = r.range(s.intensity);
        Particle {
            position,
            velocity,
            color: mul(c, [i, i, i, 1.]),
            age: 0.,
            life,
            size,
            angle: r.range(s.angle),
        }
    }
}
