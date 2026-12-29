use crate::geometry::Transform;
use crate::number::{least, most};
use crate::vector::{Node, Picture};

pub const MAX_SHADOWS: usize = 8;
pub const MAX_BLUR: f32 = 1e4;
pub(crate) const MAX_DEVIATION: f32 = 256.0;
const MARK: [f32; 2] = [8_675_309.0, 4_242_421.0];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VectorShadow {
    pub dx: f32,
    pub dy: f32,
    pub blur: f32,
    pub color: u32,
    pub is_inner: bool,
    pub is_solid: bool,
    pub is_cut_out: bool,
}

impl Default for VectorShadow {
    fn default() -> Self {
        Self { dx: 0.0, dy: 0.0, blur: 0.0, color: 0x0000_00ff, is_inner: false, is_solid: false, is_cut_out: false }
    }
}

impl VectorShadow {
    pub(crate) fn offset(&self, place: &Transform) -> [f32; 2] {
        [place.a as f32 * self.dx + place.c as f32 * self.dy, place.b as f32 * self.dx + place.d as f32 * self.dy]
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct VectorEffect {
    pub blur: f32,
    pub is_linear: bool,
    pub draws_source: bool,
    pub shadows: Vec<VectorShadow>,
}

impl Default for VectorEffect {
    fn default() -> Self {
        Self { blur: 0.0, is_linear: false, draws_source: true, shadows: Vec::new() }
    }
}

impl VectorEffect {
    pub fn scale(place: &Transform) -> f32 {
        let scale = (place.a * place.d - place.b * place.c).abs().sqrt() as f32;
        if scale.is_finite() { scale } else { 0.0 }
    }

    pub fn reach(&self, place: &Transform) -> f32 {
        let scale = Self::scale(place);
        let spread = |blur: f32| 3.0 * least(blur * scale, MAX_DEVIATION);
        let far = self.shadows.iter().map(|shadow| {
            let [dx, dy] = shadow.offset(place);
            most(dx.abs(), dy.abs()) + spread(shadow.blur)
        });
        far.reduce(|far, next| if far < next { next } else { far }).unwrap_or(0.0) + spread(self.blur)
    }

    pub fn is_valid(&self) -> bool {
        let is_blur = |blur: f32| (0.0..=MAX_BLUR).contains(&blur);
        is_blur(self.blur)
            && self.shadows.len() <= MAX_SHADOWS
            && self.shadows.iter().all(|shadow| is_blur(shadow.blur) && shadow.dx.abs() < 1e6 && shadow.dy.abs() < 1e6)
    }

    fn work(&self) -> i64 {
        1 + self.shadows.len() as i64 + if self.blur > 0.0 { 3 } else { 0 }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct VectorEffectBudget {
    left: i64,
}

impl VectorEffectBudget {
    pub const WHOLE: i64 = 1 << 24;
    pub const LARGEST_GROUP: i64 = 3_145_728;

    pub fn new(left: i64) -> Self {
        Self { left }
    }

    pub fn left(&self) -> i64 {
        self.left
    }

    pub fn largest_area(effect: &VectorEffect) -> i64 {
        Self::LARGEST_GROUP.min(Self::WHOLE / effect.work())
    }

    pub fn spend(&mut self, effect: &VectorEffect, width: i64, height: i64, picture: i64) -> bool {
        let share = picture.max(0) / 16;
        let work = effect.work();
        let Some(area) =
            width.checked_mul(height).filter(|area| width > 0 && height > 0 && *area <= Self::LARGEST_GROUP)
        else {
            return false;
        };
        if share > self.left || area > (self.left - share) / work {
            return false;
        }
        self.left -= area * work + share;
        true
    }
}

pub(crate) fn pack(effects: &[VectorEffect], nodes: impl Iterator<Item = Node> + Clone) -> Vec<f32> {
    let mut out = vec![effects.len() as f32];
    for effect in effects {
        let flags = u8::from(effect.is_linear) | u8::from(effect.draws_source) << 1;
        out.extend([effect.blur, flags.into(), effect.shadows.len() as f32]);
        for shadow in &effect.shadows {
            for value in [shadow.dx, shadow.dy] {
                out.extend([most(value, 0.0), most(-value, 0.0)]);
            }
            let kind = u8::from(shadow.is_inner) | u8::from(shadow.is_solid) << 1 | u8::from(shadow.is_cut_out) << 2;
            let (high, low) = (shadow.color >> 16, shadow.color & 0xffff);
            out.extend([shadow.blur, high as f32, low as f32, kind.into()]);
        }
    }
    let used = || nodes.clone().enumerate().filter(|(_, node)| node.effect >= 0);
    out.push(used().count() as f32);
    out.extend(used().flat_map(|(index, node)| [index as f32, node.effect as f32]));
    out.push(out.len() as f32);
    out.extend(MARK);
    out
}

pub(crate) fn unpack(picture: &mut Picture) {
    let Some(last) = picture.dashes.len().checked_sub(MARK.len() + 1) else {
        return;
    };
    let Some(count) = picture.dashes.range(last, 3).and_then(|mut tail| {
        let count = tail.next().and_then(whole);
        tail.eq(MARK).then_some(count)?
    }) else {
        return;
    };
    if count == 0 || count > last {
        return;
    }
    let start = last - count;
    let found = picture.dashes.range(start, count).and_then(|values| read(values, picture));
    if let Some((effects, used)) = found {
        picture.dashes.truncate(start);
        picture.effects = effects.into();
        let nodes = picture.nodes.to_mut();
        for (node, effect) in used {
            nodes[node].effect = effect as i32;
        }
    }
}

type Found = (Vec<VectorEffect>, Vec<(usize, usize)>);

fn read(mut values: impl ExactSizeIterator<Item = f32>, picture: &Picture) -> Option<Found> {
    let count = values.len();
    let mut number = {
        let values = &mut values;
        move || values.next()
    };
    let effect_count = number().and_then(whole).filter(|effects| *effects <= count)?;
    let mut effects = Vec::new();
    for _ in 0..effect_count {
        let blur = number()?;
        let flags = whole(number()?)?;
        let shadow_count = whole(number()?).filter(|shadows| *shadows <= MAX_SHADOWS)?;
        let mut shadows = Vec::with_capacity(shadow_count);
        for _ in 0..shadow_count {
            let (dx, dy) = (number()? - number()?, number()? - number()?);
            let blur = number()?;
            let (high, low, kind) = (whole(number()?)?, whole(number()?)?, whole(number()?)?);
            if high > 0xffff || low > 0xffff {
                return None;
            }
            shadows.push(VectorShadow {
                dx,
                dy,
                blur,
                color: (high as u32) << 16 | low as u32,
                is_inner: kind & 1 != 0,
                is_solid: kind & 2 != 0,
                is_cut_out: kind & 4 != 0,
            });
        }
        effects.push(VectorEffect { blur, is_linear: flags & 1 != 0, draws_source: flags & 2 != 0, shadows });
    }
    let used_count = number().and_then(whole).filter(|used| *used <= count)?;
    let mut used = Vec::new();
    for _ in 0..used_count {
        let (node, effect) = (whole(number()?)?, whole(number()?)?);
        if !picture.nodes.get(node)?.is_group || effect >= effects.len() {
            return None;
        }
        used.push((node, effect));
    }
    number().is_none().then_some((effects, used))
}

fn whole(value: f32) -> Option<usize> {
    ((0.0..1e7).contains(&value) && value == value.trunc()).then_some(value as usize)
}
