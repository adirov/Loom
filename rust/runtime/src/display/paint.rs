use super::theme::{Ink, Theme};
use crate::layout::style::{Align, Input};
use crate::model::Value;
use crate::values::{DYNAMIC, Result, Values};

const NONE: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub offset: [f64; 2],
    pub scale: [f64; 3],
    pub rotation: f64,
    pub flips: bool,
}

impl Default for Pose {
    fn default() -> Self {
        Self {
            offset: [0.0; 2],
            scale: [1.0; 3],
            rotation: 0.0,
            flips: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Paint {
    pub radius: f64,
    pub border: f64,
    pub opacity: f64,
    pub depth: f64,
    pub background: Ink,
    pub foreground: Ink,
    pub tint: Ink,
    pub border_ink: Ink,
    pub vector: u32,
    pub align: Align,
    pub clips: bool,
    pub corners: bool,
    pub natural: bool,
    pub insets: bool,
    pub masks: bool,
    pub has_state: bool,
    pub groups_transform: bool,
    pub separate_plane: bool,
}

impl Default for Paint {
    fn default() -> Self {
        Self {
            radius: 0.0,
            border: 0.0,
            opacity: 1.0,
            depth: 0.0,
            background: Ink::NONE,
            foreground: Ink::NONE,
            tint: Ink::NONE,
            border_ink: Ink::NONE,
            vector: NONE,
            align: Align::Start,
            clips: false,
            corners: false,
            natural: false,
            insets: false,
            masks: false,
            has_state: false,
            groups_transform: false,
            separate_plane: false,
        }
    }
}

pub(crate) mod key {
    pub const BACKGROUND: u16 = 17;
    pub const FOREGROUND: u16 = 18;
    pub const CORNER_RADIUS: u16 = 19;
    pub const BORDER_COLOR: u16 = 20;
    pub const BORDER_WIDTH: u16 = 21;
    pub const OPACITY: u16 = 22;
    pub const TEXT_ALIGN: u16 = 28;
    pub const ABOVE_NATIVES: u16 = 201;
    pub const BELOW_NATIVES: u16 = 237;
    pub const CLIP: u16 = 42;
    pub const OFFSET_X: u16 = 44;
    pub const OFFSET_Y: u16 = 45;
    pub const SCALE: u16 = 46;
    pub const ROTATION: u16 = 47;
    pub const TINT: u16 = 50;
    pub const CORNERS: u16 = 109;
    pub const SVG: u16 = 112;
    pub const SCALE_X: u16 = 146;
    pub const SCALE_Y: u16 = 147;
    pub const Z_INDEX: u16 = 174;
    pub const FLIPS: u16 = 258;
}

fn or(value: f64, default: f64) -> f64 {
    if value.is_nan() { default } else { value }
}

fn cached_ink(
    theme: &mut Theme,
    cache: &mut Vec<[Ink; 2]>,
    values: Values<'_>,
    raw: Value,
    clears: bool,
) -> Result<Ink> {
    let Value::String(id) = raw else {
        return Ok(Ink::NONE);
    };
    if id.0 < DYNAMIC {
        let idx = id.0 as usize;
        if idx < cache.len() {
            let found = cache[idx][clears as usize];
            if found != Ink::UNSET {
                return Ok(found);
            }
        }
        let name = values.string(id)?;
        let ink = theme.ink(name, clears);
        if idx >= cache.len() {
            cache.resize(idx + 1, [Ink::UNSET; 2]);
        }
        cache[idx][clears as usize] = ink;
        return Ok(ink);
    }
    Ok(theme.ink(values.string(id)?, clears))
}

impl Paint {
    #[inline(always)]
    pub(crate) fn has_color(key: u16) -> bool {
        matches!(
            key,
            key::BACKGROUND | key::FOREGROUND | key::TINT | key::BORDER_COLOR
        )
    }

    #[inline(always)]
    pub(crate) fn has(key: u16) -> bool {
        matches!(
            key,
            key::CORNER_RADIUS
                | key::BORDER_WIDTH
                | key::OPACITY
                | key::Z_INDEX
                | super::effects::key::BACKFACE
                | key::TEXT_ALIGN
                | key::ABOVE_NATIVES | key::BELOW_NATIVES
                | key::CLIP
                | key::CORNERS
                | key::SVG
        )
    }

    #[inline(always)]
    pub(crate) fn apply_color(
        &mut self,
        theme: &mut Theme,
        cache: &mut Vec<[Ink; 2]>,
        values: Values<'_>,
        key: u16,
        raw: Value,
    ) -> Result<bool> {
        match key {
            key::BACKGROUND => self.background = cached_ink(theme, cache, values, raw, false)?,
            key::FOREGROUND => self.foreground = cached_ink(theme, cache, values, raw, true)?,
            key::TINT => self.tint = cached_ink(theme, cache, values, raw, false)?,
            key::BORDER_COLOR => self.border_ink = cached_ink(theme, cache, values, raw, true)?,
            _ => return Ok(false),
        }
        Ok(true)
    }

    pub(crate) fn apply(&mut self, key: u16, value: Input<'_>) {
        match key {
            key::CORNER_RADIUS => self.radius = or(value.finite(), 0.0),
            key::BORDER_WIDTH => self.border = or(value.finite(), 0.0),
            key::OPACITY => self.opacity = or(value.finite(), 1.0),
            super::effects::key::BACKFACE => self.groups_transform = true,
            key::Z_INDEX => {
                self.groups_transform = true;
                self.depth = or(value.double().unwrap_or(0.0), -1000.0).clamp(-1000.0, 1000.0);
            }
            key::TEXT_ALIGN => {
                self.natural = value.text() == Some("natural");
                self.align = match value.text().unwrap_or("") {
                    "center" | "middle" => Align::Center,
                    "trailing" | "bottom" | "end" => Align::End,
                    "stretch" | "fill" => Align::Stretch,
                    _ => Align::Start,
                }
            }
            key::ABOVE_NATIVES | key::BELOW_NATIVES => self.separate_plane = true,
            key::CLIP => self.clips = value.truthy(),
            key::CORNERS => self.corners = !matches!(value, Input::Null),
            key::SVG => {
                let index = value.int().and_then(|i| u32::try_from(i).ok());
                self.vector = index.unwrap_or(NONE);
            }
            _ => {}
        }
    }

    pub(crate) fn apply_effects(&mut self, effects: Option<&super::effects::Effects>) {
        if let Some(effects) = effects {
            self.masks = effects.is_mask;
            if effects.segments().as_deref().is_some_and(|segments| segments.disabled) {
                self.opacity *= super::segments::DISABLED_OPACITY;
            }
        }
    }
}

impl Pose {
    pub(crate) fn apply(&mut self, key: u16, value: Input<'_>) {
        let number = value.finite();
        match key {
            key::OFFSET_X => self.offset[0] = or(number, 0.0),
            key::OFFSET_Y => self.offset[1] = or(number, 0.0),
            key::SCALE => self.scale[0] = or(number, 1.0),
            key::SCALE_X => self.scale[1] = or(number, 1.0),
            key::SCALE_Y => self.scale[2] = or(number, 1.0),
            key::ROTATION => self.rotation = or(number, 0.0),
            key::FLIPS => self.flips = value.truthy(),
            _ => {}
        }
    }

    pub(crate) fn is_still(&self) -> bool {
        let still = Self::default();
        let bits = |pose: &Self| {
            let [x, y] = pose.offset.map(f64::to_bits);
            let [all, across, down] = pose.scale.map(f64::to_bits);
            [x, y, all, across, down, pose.rotation.to_bits()]
        };
        !self.flips && bits(self) == bits(&still)
    }

    pub(crate) fn keep_equal_signs(&mut self, prior: Self) -> bool {
        let mut kept = false;
        let mut keep = |value: &mut f64, old: f64| {
            if *value == old && value.to_bits() != old.to_bits() {
                *value = old;
                kept = true;
            }
        };
        keep(&mut self.offset[0], prior.offset[0]);
        keep(&mut self.offset[1], prior.offset[1]);
        keep(&mut self.scale[0], prior.scale[0]);
        keep(&mut self.scale[1], prior.scale[1]);
        keep(&mut self.scale[2], prior.scale[2]);
        keep(&mut self.rotation, prior.rotation);
        kept
    }

    pub(crate) fn is_distorted(&self, mirrored: bool) -> bool {
        self.rotation != 0.0 || self.scale != [1.0; 3] || self.flips && mirrored
    }

    pub(crate) fn has(key: u16) -> bool {
        matches!(key, key::OFFSET_X..=key::ROTATION | key::SCALE_X | key::SCALE_Y | key::FLIPS)
    }
}
