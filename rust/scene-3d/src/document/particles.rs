use super::*;
use loom_terrain_particles::particles::{self, Spec, System};

pub(crate) struct Cloud {
    order: usize,
    at: V,
    spec: Spec<'static>,
    glyphs: Vec<u8>,
    splashes: Vec<u8>,
}

#[derive(Default)]
pub struct Alphabet {
    pub table: Vec<char>,
    pub dropped: usize,
    pub extended: bool,
}

impl Alphabet {
    pub fn new(assigned: &[u32], extended: bool) -> Option<Self> {
        if assigned.len() > 64 {
            return None;
        }
        Some(Self {
            table: assigned
                .iter()
                .copied()
                .map(char::from_u32)
                .collect::<Option<_>>()?,
            dropped: 0,
            extended,
        })
    }

    pub fn text(&mut self, text: &str, limit: usize) -> Vec<u8> {
        encode(
            text,
            limit,
            &mut self.table,
            self.extended,
            &mut self.dropped,
        )
    }
}

fn encode(
    text: &str,
    limit: usize,
    table: &mut Vec<char>,
    extended: bool,
    dropped: &mut usize,
) -> Vec<u8> {
    text.chars()
        .take(256)
        .filter_map(|c| match c as u32 {
            32..=126 => Some(c as u8),
            0xa1..=0xac
            | 0xae..=0xff
            | 0x2010..=0x2027
            | 0x2030..=0x205e
            | 0x20a0..=0x20c0
            | 0x2100..=0x214f
            | 0x2190..=0x22ff
            | 0x2500..=0x27bf
            | 0x2800..=0x28ff
                if extended =>
            {
                let slot = table.iter().position(|&v| v == c).or_else(|| {
                    if table.len() == 64 {
                        *dropped += 1;
                        return None;
                    }
                    table.push(c);
                    Some(table.len() - 1)
                })?;
                Some(128 + slot as u8)
            }
            _ => None,
        })
        .take(limit)
        .collect()
}

pub(super) fn codes(text: &str, table: &mut Vec<char>) -> Vec<u8> {
    let mut glyphs = encode(text, 16, table, true, &mut 0);
    glyphs.retain(|&code| code > 32);
    glyphs
}

pub struct ParticleSettings {
    pub at: V,
    pub spec: Spec<'static>,
    pub glyphs: Vec<u8>,
    pub splashes: Vec<u8>,
    pub rings: f32,
}

impl ParticleSettings {
    pub fn read(values: Values<'_>, value: Value, alphabet: &mut Alphabet) -> Self {
        let r = Record::new(values, value);
        let c = Cloud::from_record(0, r, |text| {
            let mut codes = alphabet.text(text, 16);
            codes.retain(|&code| code > 32);
            codes
        });
        Self {
            at: c.at,
            spec: c.spec,
            glyphs: c.glyphs,
            splashes: c.splashes,
            rings: r.float("rings", 0.).clamp(0., 1.),
        }
    }
}

pub fn particle_budget(trust: Trust) -> usize {
    match trust {
        Trust::Untrusted => 3000,
        Trust::User => 8000,
        Trust::App => 20000,
    }
}

impl Cloud {
    pub(super) fn read(order: usize, r: Record<'_>, table: &mut Vec<char>) -> Self {
        Self::from_record(order, r, |s| codes(s, table))
    }

    fn from_record(
        order: usize,
        r: Record<'_>,
        mut glyph_codes: impl FnMut(&str) -> Vec<u8>,
    ) -> Self {
        let vector = |v: Option<Value>, max: f32| {
            let v = v.unwrap_or(Value::Null);
            let p = if r.values.double(v).is_some() {
                [0., r.number(Some(v), 0.), 0.]
            } else {
                r.vector_value(v, [0.; 3])
            };
            p.map(|x| x.clamp(-max, max))
        };
        let range = |name, default, min, max| {
            let [a, b] = r.range(name, default).map(|x| x.clamp(min, max));
            [a.min(b), a.max(b)]
        };
        let (low, high) = if let Some([a @ Value::List(_), b]) = r.list("velocity") {
            let a = vector(Some(*a), 200.);
            let b = vector(Some(*b), 200.);
            (
                std::array::from_fn(|i| a[i].min(b[i])),
                std::array::from_fn(|i| a[i].max(b[i])),
            )
        } else {
            let v = vector(r.get("velocity"), 200.);
            (v, v)
        };
        let life = range("life", [2.; 2], 0.02, 60.);
        let cycle = range("cycle", life, 0.02, 120.);
        let size = r.range("size", [0.12; 2]);
        let colors = r.list("color").filter(|l| l.len() >= 2);
        let start = r.color(colors.map(|l| l[0]).or_else(|| r.get("color")), u32::MAX);
        let end = r.color(colors.map(|l| l[1]), start);
        let splash = Record::new(r.values, r.get("splash").unwrap_or(Value::Null));
        let mut glyphs = glyph_codes(r.text("glyphs").unwrap_or("*"));
        if glyphs.is_empty() {
            glyphs.push(b'*');
        }
        let splashes =
            if r.boolean("splash", false) || matches!(r.get("splash"), Some(Value::Record(_))) {
                glyph_codes(
                    splash
                        .text("glyphs")
                        .or_else(|| r.text("splash"))
                        .unwrap_or(".,'"),
                )
            } else {
                vec![]
            };
        let spec = Spec {
            count: r.float("count", 0.).clamp(0., 20000.) as usize,
            follow_camera: r.text("follow") == Some("camera"),
            area: r.vector("area", [10., 4., 10.]).map(|x| x.clamp(0.1, 200.)),
            velocity_low: low,
            velocity_high: high,
            gravity: vector(r.get("gravity"), 100.),
            wind: r.float("wind", 0.).clamp(0., 4.),
            drag: r.float("drag", 0.).clamp(0., 20.),
            wander: r.float("wander", 0.).clamp(0., 10.),
            life,
            cycle: std::array::from_fn(|i| cycle[i].max(life[i])),
            size: [
                size[0].clamp(0.005, 5.),
                size[1].clamp(if r.list("size").is_some() { 0. } else { 0.005 }, 5.),
            ],
            stretch: r.float("stretch", 0.).clamp(0., 1.),
            color_start: start,
            color_end: end,
            spin: range("spin", [0.; 2], -40., 40.),
            collide: r.boolean("collide", false),
            bounce: r.float("bounce", 0.).clamp(0., 1.),
            splash_count: if splashes.is_empty() {
                0
            } else {
                splash.float("count", 1.).clamp(1., 3.) as usize
            },
            splash_size: splash.float("size", 0.12).clamp(0.01, 2.),
            splash_life: splash.float("life", 0.16).clamp(0.02, 2.),
            far_fade: r.float("farFade", 0.).clamp(0., 1.),
            lit: r.boolean("lit", true),
            seed: r.float("seed", 1.) as i32 as u32,
            ..Spec::default()
        };
        Self {
            order,
            at: vector(r.get("at"), 1000.),
            spec,
            glyphs,
            splashes,
        }
    }
}

pub(crate) fn masks(
    detail: &mut loom_raster_3d::Details,
    table: &[char],
    known: &mut Vec<char>,
    mask: crate::driver::GlyphMask,
) {
    use loom_raster_3d::Glyph;
    if detail.particles.is_empty() && detail.grass.is_empty() && detail.glyphs.is_empty() {
        return;
    }
    known.resize(768, '\0');
    let mut prepare = |code: u8, weight: u8| {
        let shown = match code {
            0..=32 => return,
            33..=127 => char::from(code),
            _ => match table.get(usize::from(code) - 128) {
                Some(&shown) => shown,
                None => return,
            },
        };
        let key = usize::from(weight) * 256 + usize::from(code);
        if known[key] == shown {
            return;
        }
        known[key] = shown;
        let alpha = mask(shown, [Glyph::WIDTH, Glyph::HEIGHT], weight != 0);
        if detail.masks.len() <= key {
            detail.masks.resize(key + 1, None);
            detail.letters.resize(key + 1, None);
        }
        let glyph = alpha.and_then(|a| Glyph::card(&a, weight == 2));
        detail.masks[key] = glyph.clone();
        detail.letters[key] = glyph;
    };
    for card in &detail.particles {
        prepare(card.code, 0);
    }
    for field in &detail.grass {
        for blade in &field.blades {
            prepare(blade.glyph as u8, field.weight);
        }
    }
    for material in &detail.glyphs {
        for &code in &material.codes {
            prepare(code, material.weight);
        }
    }
}

pub(crate) fn draw(
    clouds: &HashMap<u64, Cloud>,
    snapshot: &Snapshot<'_>,
    scene: &mut loom_raster_3d::Scene,
    trust: Trust,
    wind: V,
) -> bool {
    let cards = &mut scene.detail.particles;
    cards.clear();
    if clouds.is_empty() {
        return false;
    }
    let view = &scene.view;
    let planes = crate::camera::planes(view.view_proj);
    let mut entries: Vec<_> = clouds.iter().collect();
    entries.sort_unstable_by_key(|(_, c)| c.order);
    let mut ranked = Vec::new();
    for (&key, c) in entries.into_iter().take(256) {
        let Some(node) = snapshot.authored(key).and_then(|id| snapshot.get(id)) else {
            continue;
        };
        if !node.shown || c.spec.count == 0 {
            continue;
        }
        let centre = add(
            if c.spec.follow_camera {
                view.eye
            } else {
                xyz(node.world[3])
            },
            c.at,
        );
        let rank = if c.spec.follow_camera {
            -1.
        } else {
            let Ok(b) = c.spec.bounds(centre, wind) else {
                continue;
            };
            if !(Bounds { lo: b.lo, hi: b.hi }).visible(&planes, 0.) {
                continue;
            }
            let delta = sub(
                std::array::from_fn(|i| view.eye[i].clamp(b.lo[i], b.hi[i])),
                view.eye,
            );
            dot(delta, delta).sqrt()
        };
        let spec = Spec {
            glyphs: &c.glyphs,
            splash_glyphs: &c.splashes,
            ..c.spec
        };
        if let Ok(system) = System::prepare(&spec, centre, wind, None) {
            ranked.push((rank, system));
        }
    }
    ranked.sort_by(|a, b| a.0.total_cmp(&b.0));
    let systems: Vec<_> = ranked
        .into_iter()
        .take(particles::MAX_SYSTEMS)
        .map(|(_, s)| s)
        .collect();
    let frame = particles::Frame {
        time: scene.detail.time,
        eye: view.eye,
        right: view.right,
        up: view.up,
        budget: particle_budget(trust),
    };
    let mut result = Vec::new();
    if particles::step(&systems, &frame, None, &mut result).is_ok() {
        cards.extend(result.into_iter().map(|c| loom_raster_3d::ParticleCard {
            centre: c.centre,
            across: c.across,
            along: c.along,
            color: c.color,
            code: c.code,
            lit: c.is_lit,
            narrow: c.is_narrow,
        }));
    }
    !systems.is_empty()
}
