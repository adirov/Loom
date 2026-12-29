use super::*;
use loom_raster_3d::{GlyphMaterial, GrassBlade, GrassField, LiveGlyphs};

fn weight(r: Record<'_>) -> u8 {
    match r.text("weight") {
        Some("bold") => 1,
        Some("heavy") => 2,
        _ => 0,
    }
}

fn live(r: Record<'_>) -> LiveGlyphs {
    let Some(value) = r.get("live") else {
        return LiveGlyphs::default();
    };
    if matches!(value, Value::Null | Value::Bool(false)) {
        return LiveGlyphs::default();
    }
    let r = Record::new(r.values, value);
    LiveGlyphs {
        rate: r.float("rate", 0.15).clamp(0., 20.),
        motion: r.float("motion", 1.).clamp(0., 20.),
        wind: r.float("wind", 1.).clamp(0., 20.),
        light: r.float("light", 0.).clamp(0., 20.),
    }
}

pub(super) fn material(r: Record<'_>, table: &mut Vec<char>) -> GlyphMaterial {
    let (alphabet, scale, fill, sparse) = match r.text("alphabet").unwrap_or("stone") {
        "stone" => ("##ooo+++::", 1., 0.08, 0.),
        "foliage" => (r"//\\Y", 1.35, 0.045, 0.28),
        "cloth" => ("======+++", 0.62, 0.08, 0.),
        "metal" => ("===##", 0.62, 0.08, 0.),
        "soil" => ("..,,::'`-~", 1., 0.07, 0.3),
        "wood" => ("==-=-=|:", 1., 0.08, 0.),
        "skin" => ("::..o", 0.62, 0.3, 0.15),
        custom => (custom, 1., 0.08, 0.),
    };
    let mut codes = particles::codes(alphabet, table);
    if codes.is_empty() {
        codes = b"##ooo+++::".to_vec();
    }
    let scale = scale * r.float("scale", 1.).clamp(0.05, 20.);
    GlyphMaterial {
        codes,
        cell: [0.105 * scale, 0.15 * scale],
        sparse,
        fill: r.float("fill", fill).clamp(0., 1.),
        grain: r.float("grain", 0.3).clamp(0., 1.),
        ink: r.float("ink", 1.35).clamp(0.5, 4.),
        ink_floor: r.float("inkFloor", 0.).clamp(0., 1.),
        cutout: r.float("cutout", 0.).clamp(0., 1.),
        weight: weight(r),
        live: live(r),
        water: false,
    }
}

fn unit(h: u32) -> f32 {
    (h & 65535) as f32 / 65535.
}

struct Scatter(u32);
impl Scatter {
    fn hash(&self, x: i32, z: i32, salt: u32) -> u32 {
        let h = (x as u32)
            .wrapping_mul(0x8da6_b343)
            .wrapping_add((z as u32).wrapping_mul(0xd816_3841))
            .wrapping_add((self.0 ^ salt).wrapping_mul(0xcb1a_b31f));
        let h = (h ^ (h >> 15)).wrapping_mul(0x2c1b_3c6d);
        let h = (h ^ (h >> 12)).wrapping_mul(0x297a_2d39);
        h ^ (h >> 15)
    }

    fn noise(&self, x: f32, z: f32) -> f32 {
        let (ix, iz) = (x.floor() as i32, z.floor() as i32);
        let ease = |t: f32| t * t * (3. - 2. * t);
        let sx = ease(x - ix as f32);
        let row = |i| {
            let a = unit(self.hash(ix, i, 77));
            a + (unit(self.hash(ix + 1, i, 77)) - a) * sx
        };
        let a = row(iz);
        a + (row(iz + 1) - a) * ease(z - iz as f32)
    }
}

fn shapes<const N: usize>(r: Record<'_>, name: &str) -> Vec<[f32; N]> {
    r.list(name)
        .unwrap_or_default()
        .iter()
        .take(64)
        .filter_map(|&v| {
            let Value::List(id) = v else { return None };
            let list = r.values.list(id).ok()?;
            (list.len() >= N).then(|| std::array::from_fn(|i| r.number(Some(list[i]), 0.)))
        })
        .collect()
}

pub struct Meadow {
    pub lo: V,
    pub hi: V,
    pub radius: f32,
    pub sway: f32,
    pub weight: u8,
    pub blades: Vec<GrassBlade>,
}

impl Meadow {
    pub fn read(values: Values<'_>, value: Value, codes: &[u8], budget: usize) -> Self {
        Self::new(
            Record::new(values, value),
            budget.min(Trust::App.detail_limits().grass),
            codes,
        )
    }

    fn new(r: Record<'_>, cap: usize, glyphs: &[u8]) -> Self {
        let area = r.list("area").unwrap_or_default();
        let width = r.number(area.first().copied(), 10.).clamp(0.1, 1000.);
        let depth = r.number(area.get(1).copied(), width).clamp(0.1, 1000.);
        let height = r.float("height", 0.35).clamp(0.02, 10.);
        let mut meadow = Self {
            lo: [-width / 2. - height, 0., -depth / 2. - height],
            hi: [width / 2. + height, height * 1.4, depth / 2. + height],
            radius: r.float("pushRadius", 1.).clamp(0.1, 10.),
            sway: r.float("sway", 1.).clamp(0., 4.),
            weight: weight(r),
            blades: Vec::new(),
        };
        meadow.scatter(r, cap, glyphs, width, depth, height);
        meadow
    }

    fn scatter(
        &mut self,
        r: Record<'_>,
        cap: usize,
        glyphs: &[u8],
        width: f32,
        depth: f32,
        height: f32,
    ) {
        let density = r.float("density", 8.).clamp(0., 400.);
        if cap == 0 || density == 0. {
            return;
        }
        let step = (1. / density.sqrt()).max((width * depth / (4 * cap) as f32).sqrt());
        let (nx, nz) = ((width / step) as i32, (depth / step) as i32);
        self.blades.reserve(cap.min((nx * nz) as usize));
        let patches = r.float("patches", 0.35).clamp(0., 0.95);
        let s = Scatter(r.float("seed", 1.) as i64 as u32);
        let glyphs = if glyphs.is_empty() { br"/\|" } else { glyphs };
        let mut colors: Vec<_> = r
            .list("colors")
            .unwrap_or_default()
            .iter()
            .take(8)
            .map(|&v| r.color(Some(v), 0xff5f8a4a))
            .collect();
        if colors.is_empty() {
            colors.extend([0xff5f8a4a, 0xff7aa35a, 0xff4c7340]);
        }
        let holes = shapes::<3>(r, "holes");
        let paths = shapes::<5>(r, "paths");
        for iz in 0..nz {
            for ix in 0..nx {
                let h = s.hash(ix, iz, 1);
                let x = -width / 2. + (ix as f32 + unit(h)) * step;
                let z = -depth / 2. + (iz as f32 + unit(h >> 16)) * step;
                if patches > 0.
                    && s.noise(x / 3., z / 3.) * 0.7 + s.noise(x / 1.1 + 31., z / 1.1 + 17.) * 0.3
                        < patches
                {
                    continue;
                }
                let edge = 0.85 + 0.3 * unit(s.hash(ix, iz, 5));
                let inside = |dx: f32, dz: f32, radius: f32| {
                    dx * dx + dz * dz < (radius.max(0.) * edge).powi(2)
                };
                if holes.iter().any(|&[a, b, r]| inside(x - a, z - b, r)) {
                    continue;
                }
                if paths.iter().any(|&[a, b, c, d, w]| {
                    let (dx, dz) = (c - a, d - b);
                    let length = dx * dx + dz * dz;
                    let t = if length > 0. {
                        (((x - a) * dx + (z - b) * dz) / length).clamp(0., 1.)
                    } else {
                        0.
                    };
                    inside(x - (a + dx * t), z - (b + dz * t), w / 2.)
                }) {
                    continue;
                }
                let g = s.hash(ix, iz, 9);
                let tint = 0.8 + 0.35 * unit(g >> 16);
                let color = colors[(g >> 8) as usize % colors.len()];
                let channel = |shift: u32| {
                    ((((color >> shift) & 255) as f32 * tint).min(255.) as u32) << shift
                };
                self.blades.push(GrassBlade {
                    root: [x, 0., z],
                    height: height * (0.65 + 0.7 * unit(s.hash(ix, iz, 3))),
                    glyph: u32::from(glyphs[(g & 255) as usize % glyphs.len()]) | (g & 0xff000000),
                    color: channel(0) | channel(8) | channel(16) | 0xff000000,
                });
                if self.blades.len() == cap {
                    return;
                }
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct Grass {
    fields: HashMap<u64, (usize, GrassField)>,
    shown: Vec<u64>,
}
impl Grass {
    pub(super) fn reclaim(&mut self, detail: &mut loom_raster_3d::Details) {
        for (key, field) in self.shown.drain(..).zip(detail.grass.drain(..)) {
            if let Some((_, slot)) = self.fields.get_mut(&key) {
                *slot = field;
            }
        }
    }
    pub(super) fn retain(&mut self, mut keep: impl FnMut(u64) -> bool) {
        self.fields.retain(|&key, _| keep(key));
    }
    pub(super) fn remove(&mut self, key: u64) {
        self.fields.remove(&key);
    }
    pub(super) fn read(
        &mut self,
        element: Element,
        r: Record<'_>,
        limit: usize,
        table: &mut Vec<char>,
    ) {
        let used = self
            .fields
            .values()
            .map(|(_, f)| f.blades.len())
            .sum::<usize>();
        let spec = Record::new(r.values, r.get("grass").unwrap_or(Value::Null));
        let remaining = limit.saturating_sub(used);
        if remaining == 0 || spec.float("density", 8.) <= 0. {
            return;
        }
        let codes = particles::codes(spec.text("glyphs").unwrap_or(r"/\|"), table);
        let meadow = Meadow::new(spec, remaining, &codes);
        let field = GrassField {
            blades: meadow.blades,
            sway: meadow.sway,
            weight: meadow.weight,
            live: live(spec),
            receives: r.boolean("receiveShadow", true),
            ..GrassField::default()
        };
        if !field.blades.is_empty() {
            self.fields.insert(element.key, (element.index, field));
        }
    }
    pub(crate) fn draw(&mut self, snapshot: &Snapshot<'_>, detail: &mut loom_raster_3d::Details) {
        self.reclaim(detail);
        self.shown
            .extend(self.fields.keys().copied().filter(|&key| {
                snapshot
                    .authored(key)
                    .and_then(|id| snapshot.get(id))
                    .is_some_and(|node| node.shown)
            }));
        self.shown.sort_unstable_by_key(|key| self.fields[key].0);
        for &key in &self.shown {
            let node = snapshot
                .authored(key)
                .and_then(|id| snapshot.get(id))
                .unwrap();
            let mut field = std::mem::take(&mut self.fields.get_mut(&key).unwrap().1);
            field.transform = node.world;
            detail.grass.push(field);
        }
    }
}
