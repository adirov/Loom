use crate::block::{Block, at, put};
use crate::math::{add, at_least, at_most, cross, dot, floor, mix, mul, scale, sub, unit};
use crate::{ShadowMap, ShadowProjection, Surface};

const CONTACT_LIMIT: usize = 4;

#[derive(Debug, Clone, Copy)]
pub struct PointLight {
    pub position: [f32; 3],
    pub range: f32,
    pub color: [f32; 3],
}

#[derive(Debug, Clone)]
pub struct Light {
    pub sun: [f32; 3],
    pub ambient: [f32; 3],
    pub towards_sun: [f32; 3],
    pub points: Vec<PointLight>,
    pub contacts: Vec<Contact>,
    pub projection: Option<ShadowProjection>,
    pub strength: f32,
    pub shadow_ambient: f32,
    pub fog: Option<[f32; 2]>,
    pub fog_color: [f32; 3],
    pub mist: f32,
    pub clouds: Option<Clouds>,
}

impl Default for Light {
    fn default() -> Self {
        Self {
            sun: [0.75; 3],
            ambient: [0.45; 3],
            towards_sun: unit([0.4, 1., 0.3]),
            points: Vec::new(),
            contacts: Vec::new(),
            projection: None,
            strength: 0.65,
            shadow_ambient: 1.,
            fog: None,
            fog_color: [0.; 3],
            mist: 0.,
            clouds: None,
        }
    }
}

impl Light {
    pub fn linear_default() -> Self {
        Self { sun: [0.8; 3], ambient: [0.2; 3], ..Self::default() }
    }

    pub fn consider_contact(&mut self, lo: [f32; 3], hi: [f32; 3], target: [f32; 3]) -> bool {
        let bounds = sub(hi, lo);
        let width = bounds[0].min(bounds[2]);
        let height = bounds[1];
        if !bounds.into_iter().all(f32::is_finite) || width <= 0.01 || height <= 0.01 {
            return false;
        }
        let [x, _, z] = scale(add(lo, hi), 0.5);
        let distance = |center: [f32; 3]| {
            let delta = [center[0] - target[0], 0., center[2] - target[2]];
            dot(delta, delta).sqrt()
        };
        let reach = distance([x, 0., z]);
        if !reach.is_finite() {
            return false;
        }
        let index = self
            .contacts
            .iter()
            .take(CONTACT_LIMIT)
            .position(|contact| reach < distance(contact.center))
            .unwrap_or(self.contacts.len());
        if index >= CONTACT_LIMIT {
            return false;
        }
        let radius = (width * 0.35).min(height * 0.45);
        let bottom = lo[1] + radius;
        let top = bottom.max(hi[1] - radius);
        self.contacts.truncate(CONTACT_LIMIT - 1);
        self.contacts.insert(index, Contact::new([x, bottom, z], [x, top, z], radius));
        true
    }

    pub(crate) fn prepare(&mut self, source: &Self) {
        self.sun = source.sun;
        self.ambient = source.ambient;
        self.towards_sun = source.towards_sun;
        self.points.clear();
        self.points.extend_from_slice(&source.points[..source.points.len().min(4)]);
        self.contacts.clear();
        if source.ambient != [0.; 3] || !self.points.is_empty() {
            self.contacts.extend_from_slice(&source.contacts[..source.contacts.len().min(CONTACT_LIMIT)]);
        }
        self.projection = source.projection;
        self.strength = source.strength;
        self.shadow_ambient = source.shadow_ambient;
        self.fog = source.fog;
        self.fog_color = source.fog_color;
        self.mist = source.mist;
        self.clouds = source.clouds;
    }

    pub(crate) fn bytes(&self) -> usize {
        self.points.capacity() * size_of::<PointLight>() + self.contacts.capacity() * size_of::<Contact>()
    }

    #[inline]
    pub fn fogs(&self) -> bool {
        self.fog.is_some() || self.mist > 0.
    }

    #[inline]
    pub fn distance_fogged(&self, eye: [f32; 3], color: [f32; 3], world: [f32; 3]) -> [f32; 3] {
        let Some([start, end]) = self.fog else {
            return color;
        };
        let offset = sub(eye, world);
        let amount = (dot(offset, offset).sqrt() - start) / at_least(end - start, 1e-3);
        mix(color, self.fog_color, share(amount))
    }

    #[inline]
    pub fn fogged(&self, eye: [f32; 3], color: [f32; 3], world: [f32; 3]) -> [f32; 3] {
        let color = self.distance_fogged(eye, color, world);
        if self.mist > 0. { self.misted(color, world) } else { color }
    }

    #[inline]
    fn misted(&self, color: [f32; 3], world: [f32; 3]) -> [f32; 3] {
        let amount = self.mist * 0.4 * (-at_least(world[1], 0.) * 1.2).exp();
        mix(color, self.fog_color, amount)
    }

    pub fn is_uniform(&self, surface: &Surface, shadow: Option<&ShadowMap>) -> bool {
        surface.kind == 0
            || (surface.kind == 1
                && (self.clouds.is_none() || self.sun == [0.; 3])
                && self.points.is_empty()
                && self.contacts.is_empty()
                && (shadow.is_none() || !surface.receives))
    }

    pub fn glyph_level(&self, world: [f32; 3], normal: [f32; 3], shadow: Option<&ShadowMap>) -> f32 {
        let normal = unit(normal);
        let facing = dot(normal, self.towards_sun).max(0.);
        let mut visibility = 1.;
        if facing > 0. {
            if let Some(map) = shadow {
                visibility = map.visibility(world, normal);
            }
            if let Some(clouds) = self.clouds
                && self.sun != [0.; 3]
            {
                visibility *= clouds.sunlight(world);
            }
        }
        let weights = [0.3, 0.5, 0.2];
        8. * facing * visibility * dot(self.sun, weights).min(2.) + 2. * dot(self.ambient, weights)
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub fn color(
        &self,
        eye: [f32; 3],
        surface: &Surface,
        base: [f32; 3],
        occlusion: f32,
        world: [f32; 3],
        normal: [f32; 3],
        shadow: Option<&ShadowMap>,
    ) -> [f32; 3] {
        if surface.kind == 0 {
            return base;
        }
        let n = unit(normal);
        let facing = at_least(dot(n, self.towards_sun), 0.);
        let shadow = shadow.filter(|_| surface.receives);
        let visibility = shadow.filter(|_| facing > 0.).map_or(1., |map| map.visibility(world, n));
        let mut contact = 1.;
        for capsule in self.contacts.iter().take(CONTACT_LIMIT) {
            contact *= capsule.ambient(world, n);
        }
        let mut keeps = self.keeps(self.shades(shadow.is_some()), facing, visibility);
        if let Some(clouds) = self.moving_clouds()
            && facing > 0.
        {
            keeps.1 *= clouds.sunlight(world);
        }
        let mut light = self.daylight(n, facing, occlusion, contact, keeps);
        for point in self.points.iter().take(4) {
            let mut diffuse = point.reach(world, n);
            if !self.contacts.is_empty() && surface.receives && diffuse > 0. {
                diffuse *= self.passed(point, world) * contact;
            }
            light = add(light, scale(point.color, diffuse));
        }
        let diffuse = mul(base, light);
        if surface.kind != 2 {
            return diffuse;
        }
        let (graze, mirrored) = self.mirrored(eye, world, n);
        let highlight = if facing > 0. && mirrored > surface.highlight_edge {
            mirrored.powf(surface.shininess) * (surface.shininess + 8.) / 25. * facing
        } else {
            0.
        };
        let finish = (surface.metalness, surface.gloss);
        self.polished(base, diffuse, occlusion, graze, highlight * visibility, finish)
    }

    fn moving_clouds(&self) -> Option<Clouds> {
        self.clouds.filter(|_| self.sun != [0.; 3])
    }

    fn passed(&self, point: &PointLight, world: [f32; 3]) -> f32 {
        let offset = sub(point.position, world);
        let distance = dot(offset, offset).sqrt();
        let reach = at_least(distance, 1e-4);
        let direction = offset.map(|v| v / reach);
        let mut visible = 1.;
        for capsule in self.contacts.iter().take(CONTACT_LIMIT) {
            visible *= capsule.visibility(world, direction, distance);
        }
        visible
    }

    fn shades(&self, is_shaded: bool) -> (f32, f32) {
        if is_shaded { (self.shadow_ambient, self.strength) } else { (1., 0.) }
    }

    #[inline(always)]
    fn keeps(&self, (dim, strength): (f32, f32), facing: f32, visibility: f32) -> (f32, f32) {
        let t = at_most(facing * 5., 1.);
        let ambient = dim + (1. - dim) * visibility * t * t * (3. - 2. * t);
        (ambient, 1. - strength * (1. - visibility))
    }

    #[inline(always)]
    fn daylight(&self, n: [f32; 3], facing: f32, open: f32, contact: f32, keeps: (f32, f32)) -> [f32; 3] {
        let sky = (0.8 + 0.2 * n[1]) * open * keeps.0 * contact;
        let sun = facing * (0.75 + 0.25 * open) * keeps.1;
        add(scale(self.ambient, sky), scale(self.sun, sun))
    }

    #[inline(always)]
    fn mirrored(&self, eye: [f32; 3], world: [f32; 3], n: [f32; 3]) -> (f32, f32) {
        let towards_eye = unit(sub(eye, world));
        (1. - at_least(dot(n, towards_eye), 0.), dot(n, unit(add(towards_eye, self.towards_sun))))
    }

    #[inline(always)]
    fn polished(
        &self,
        base: [f32; 3],
        diffuse: [f32; 3],
        open: f32,
        graze: f32,
        highlight: f32,
        (metalness, gloss): (f32, f32),
    ) -> [f32; 3] {
        let mirror = mix([0.04; 3], base, metalness);
        let squared = graze * graze;
        let reflected = mix(mirror, [1.; 3], squared * squared * graze * gloss * 0.5);
        let radiance = add(scale(self.sun, highlight), scale(self.ambient, 0.5 * open));
        add(scale(diffuse, 1. - metalness), mul(reflected, radiance))
    }

    pub(crate) fn fog_rows(&self, eye: [f32; 3], block: &mut Block) {
        let count = block.length();
        if self.fog.is_some() {
            for i in 0..count {
                put(self.distance_fogged(eye, at(&block.lit, i), at(&block.world, i)), i, &mut block.lit);
            }
        }
        if self.mist > 0. {
            for i in 0..count {
                put(self.misted(at(&block.lit, i), at(&block.world, i)), i, &mut block.lit);
            }
        }
    }

    pub(crate) fn light_rows(&self, eye: [f32; 3], surface: &Surface, block: &mut Block, shadow: Option<&ShadowMap>) {
        let count = block.length();
        if surface.kind == 0 {
            block.lit = block.color;
            return;
        }
        for i in 0..count {
            let n = unit(at(&block.normal, i));
            put(n, i, &mut block.normal);
            block.sun[i] = at_least(dot(n, self.towards_sun), 0.);
        }
        block.shown[..count].fill(1.);
        block.near[..count].fill(1.);
        block.shine[..count].fill(1.);
        let shadow = shadow.filter(|_| surface.receives);
        if let Some(map) = shadow {
            map.show_rows(block);
        }
        for capsule in self.contacts.iter().take(CONTACT_LIMIT) {
            for i in 0..count {
                block.near[i] *= capsule.ambient(at(&block.world, i), at(&block.normal, i));
            }
        }
        if let Some(clouds) = self.moving_clouds() {
            for i in 0..count {
                if block.sun[i] > 0. {
                    block.shine[i] = clouds.sunlight(at(&block.world, i));
                }
            }
        }
        let shades = self.shades(shadow.is_some());
        for i in 0..count {
            let facing = block.sun[i];
            let (ambient, sun) = self.keeps(shades, facing, block.shown[i]);
            let keeps = (ambient, sun * block.shine[i]);
            let light = self.daylight(at(&block.normal, i), facing, block.open[i], block.near[i], keeps);
            put(light, i, &mut block.lit);
        }
        for point in self.points.iter().take(4) {
            for i in 0..count {
                block.shine[i] = point.reach(at(&block.world, i), at(&block.normal, i));
            }
            if !self.contacts.is_empty() && surface.receives {
                for i in 0..count {
                    if block.shine[i] > 0. {
                        block.shine[i] *= self.passed(point, at(&block.world, i)) * block.near[i];
                    }
                }
            }
            for i in 0..count {
                put(add(at(&block.lit, i), scale(point.color, block.shine[i])), i, &mut block.lit);
            }
        }
        for i in 0..count {
            put(mul(at(&block.color, i), at(&block.lit, i)), i, &mut block.lit);
        }
        if surface.kind == 2 {
            self.polish_rows(eye, surface, block);
        }
    }

    fn polish_rows(&self, eye: [f32; 3], surface: &Surface, block: &mut Block) {
        let count = block.length();
        let has_finish = surface.finish_map.is_some();
        if has_finish {
            for i in 0..count {
                block.gloss[i] = 1. - block.gloss[i] * (1. - surface.gloss);
                block.metal[i] *= surface.metalness;
            }
        } else {
            block.gloss[..count].fill(surface.gloss);
            block.metal[..count].fill(surface.metalness);
        }
        for i in 0..count {
            (block.graze[i], block.mirrored[i]) = self.mirrored(eye, at(&block.world, i), at(&block.normal, i));
        }
        let least = if has_finish { 0. } else { surface.highlight_edge };
        for i in 0..count {
            let (facing, mirrored) = (block.sun[i], block.mirrored[i]);
            block.shine[i] = 0.;
            if facing > 0. && mirrored > least {
                let (shininess, edge) = if has_finish {
                    let shininess = (10. * block.gloss[i] + 1.).exp2();
                    (shininess, (-20. / shininess).exp2())
                } else {
                    (surface.shininess, surface.highlight_edge)
                };
                if mirrored > edge {
                    let highlight = mirrored.powf(shininess) * (shininess + 8.) / 25. * facing;
                    block.shine[i] = highlight * block.shown[i];
                }
            }
        }
        for i in 0..count {
            let (base, diffuse, finish) = (at(&block.color, i), at(&block.lit, i), (block.metal[i], block.gloss[i]));
            let color = self.polished(base, diffuse, block.open[i], block.graze[i], block.shine[i], finish);
            put(color, i, &mut block.lit);
        }
    }
}

impl PointLight {
    #[inline(always)]
    fn reach(&self, world: [f32; 3], n: [f32; 3]) -> f32 {
        let offset = sub(self.position, world);
        let distance = dot(offset, offset).sqrt();
        let fade = share(1. - distance / self.range);
        let reach = at_least(distance, 1e-4);
        at_least(dot(n, offset) / reach, 0.) * fade * fade
    }
}

#[inline]
fn share(v: f32) -> f32 {
    if v >= 0. { at_most(v, 1.) } else { 0. }
}

#[derive(Clone, Copy, Debug)]
pub struct Relief {
    along_u: [f32; 3],
    along_v: [f32; 3],
}

impl Relief {
    pub fn new(world: [[f32; 3]; 3], normal: [[f32; 3]; 3], uv: [[f32; 2]; 3], upside_down: bool) -> Self {
        let p1 = sub(world[1], world[0]);
        let p2 = sub(world[2], world[0]);
        let t1 = sub(uv[1], uv[0]);
        let t2 = sub(uv[2], uv[0]);
        let mut along_u = sub(scale(p1, t2[0]), scale(p2, t1[0]));
        let mut along_v = sub(scale(p2, t1[1]), scale(p1, t2[1]));
        if upside_down {
            along_v = scale(along_v, -1.);
        }
        if dot(cross(p1, p2), add(add(normal[0], normal[1]), normal[2])) < 0. {
            along_u = scale(along_u, -1.);
            along_v = scale(along_v, -1.);
        }
        Self { along_u, along_v }
    }

    pub fn normal(&self, plain: [f32; 3], texel: [f32; 3], strength: f32) -> [f32; 3] {
        raised(self.axes(), plain, texel, strength)
    }

    pub(crate) fn axes(&self) -> [[f32; 3]; 2] {
        [self.along_u, self.along_v]
    }
}

#[inline(always)]
pub(crate) fn raised([u, v]: [[f32; 3]; 2], plain: [f32; 3], texel: [f32; 3], strength: f32) -> [f32; 3] {
    let up = unit(plain);
    let right = cross(up, u);
    let above = cross(up, v);
    let (a, b) = (dot(right, right), dot(above, above));
    let longest = if b.is_nan() { a } else { at_least(a, b) }.sqrt();
    let share = if longest > 0. { strength / longest } else { 0. };
    let outward = if longest > 0. { texel[2] * 2. - 1. } else { 1. };
    let across = scale(right, (texel[0] * 2. - 1.) * share);
    let along = scale(above, (texel[1] * 2. - 1.) * share);
    add(add(across, along), scale(up, outward))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    a: [f32; 3],
    center: [f32; 3],
    axis: f32,
    axis_squared: f32,
    radius: f32,
    radius_squared: f32,
    ambient_reach: f32,
    point_reach: f32,
}

impl Contact {
    pub(crate) fn endpoints(&self) -> [[f32; 4]; 2] {
        let [x, y, z] = self.a;
        [[x, y, z, self.radius], [x, y + self.axis, z, 0.]]
    }

    pub fn new(a: [f32; 3], b: [f32; 3], radius: f32) -> Self {
        let axis = b[1] - a[1];
        let reach = axis * 0.5 + radius * 5.;
        let span = axis * 0.5 + radius * 12.;
        Self {
            a,
            center: scale(add(a, b), 0.5),
            axis,
            axis_squared: axis * axis,
            radius,
            radius_squared: radius * radius,
            ambient_reach: reach * reach,
            point_reach: span * span,
        }
    }

    fn ambient(&self, world: [f32; 3], normal: [f32; 3]) -> f32 {
        let offset = sub(world, self.center);
        if dot(offset, offset) > self.ambient_reach {
            return 1.;
        }
        let fraction = (world[1] - self.a[1]) * self.axis / at_least(self.axis_squared, 1e-6);
        let mut delta = sub(self.a, world);
        if fraction > 0. {
            delta[1] = self.a[1] + self.axis * at_most(fraction, 1.) - world[1];
        }
        let length = dot(delta, delta).sqrt();
        if length < 1e-4 || length > self.radius * 6. {
            return 1.;
        }
        let facing = at_least(dot(normal, delta.map(|v| v / length)), 0.);
        1. - at_most(facing * at_most(self.radius_squared / (length * length), 1.), 1.) * 0.8
    }

    fn visibility(&self, world: [f32; 3], direction: [f32; 3], distance: f32) -> f32 {
        let offset = sub(world, self.center);
        if dot(offset, offset) > self.point_reach {
            return 1.;
        }
        let mut delta = sub(world, self.a);
        let along = self.axis * direction[1];
        let denominator = self.axis_squared - along * along;
        let mut projected = dot(delta, direction);
        let numerator = self.axis * delta[1] - projected * along;
        if numerator > 0. && denominator > 1e-6 {
            delta[1] = world[1] - (self.a[1] + self.axis * (numerator / denominator).min(1.));
            projected = dot(delta, direction);
        }
        if projected >= 0. {
            return 1.;
        }
        let discriminant = projected * projected - (dot(delta, delta) - self.radius_squared);
        let hit = if discriminant > 0. { -projected - discriminant.sqrt() } else { -projected };
        if hit <= 0. || hit > distance {
            return 1.;
        }
        let gap = (self.radius_squared - discriminant).max(0.).sqrt() - self.radius;
        let width = 7.5 * gap;
        if width >= hit {
            return 1.;
        }
        if width <= 0. {
            return 0.;
        }
        let t = width / hit;
        t * t * (3. - 2. * t)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Clouds {
    drift: [f32; 2],
    scale: f32,
    darkness: f32,
    low: f32,
    width: f32,
}

impl Clouds {
    pub(crate) fn uniforms(&self) -> [[f32; 4]; 2] {
        let edge = self.width * 0.5;
        [[1. - self.low - edge, self.scale, (edge - 0.02) / 0.28, self.darkness], [self.drift[0], self.drift[1], 0., 0.]]
    }

    pub fn new([coverage, scale, softness, darkness]: [f32; 4], drift: [f32; 2]) -> Self {
        let edge = 0.02 + 0.28 * softness;
        Self { drift, scale: scale.max(0.5), darkness, low: 1. - coverage - edge, width: 2. * edge }
    }

    pub fn sunlight(&self, world: [f32; 3]) -> f32 {
        let x = (world[0] + self.drift[0]) / self.scale;
        let y = (world[2] + self.drift[1]) / self.scale;
        let n = noise(x, y) * 0.65 + noise(x * 2.13 + 17.3, y * 2.13 + 17.3) * 0.35;
        let t = share((n - self.low) / self.width);
        1. - self.darkness * t * t * (3. - 2. * t)
    }
}

fn noise(x: f32, y: f32) -> f32 {
    let left = floor(x);
    let top = floor(y);
    let range = -2_147_483_648.0..2_147_483_648.0;
    if !range.contains(&left) || !range.contains(&top) {
        return 0.;
    }
    let smooth = |t: f32| t * t * (3. - 2. * t);
    let i = smooth(x - left);
    let j = smooth(y - top);
    const RIGHT: u32 = 0x8da6b343;
    const DOWN: u32 = 0xd8163841;
    let seed = (left as i32 as u32).wrapping_mul(RIGHT).wrapping_add((top as i32 as u32).wrapping_mul(DOWN));
    let sample = |mut h: u32| {
        h ^= h >> 15;
        h = h.wrapping_mul(0x2c1b3c6d);
        h ^= h >> 12;
        h = h.wrapping_mul(0x297a2d39);
        h ^= h >> 15;
        (h & 0xffff) as f32 / 65535.
    };
    let a = sample(seed);
    let b = sample(seed.wrapping_add(RIGHT));
    let c = sample(seed.wrapping_add(DOWN));
    let d = sample(seed.wrapping_add(RIGHT.wrapping_add(DOWN)));
    let upper = a + (b - a) * i;
    let lower = c + (d - c) * i;
    upper + (lower - upper) * j
}
