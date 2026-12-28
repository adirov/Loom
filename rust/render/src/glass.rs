use crate::{
    TableRange,
    list::{BoxShape, Glass, Quad, Shadow},
    runtime::{Rgba, Theme, packed},
};

#[derive(Clone, Copy, Debug, Default)]
pub enum Appearance {
    #[default]
    System,
    Dark,
    Light,
    Chrome,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Panel {
    pub appearance: Appearance,
    pub radius: Option<f64>,
    pub tint: Option<Rgba>,
    pub tint_alpha: Option<f64>,
    pub custom_tint: bool,
    pub force_blur: bool,
    pub border: Option<bool>,
    pub shadow: Option<bool>,
    pub reduce_transparency: bool,
    pub clear: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Frost {
    pub blur: f64,
    pub saturation: f64,
    pub brightness: f64,
    pub tone: u32,
    pub darken: u32,
    pub tint: u32,
    pub edge: f64,
}

impl Frost {
    pub fn valid(self) -> bool {
        (0.0..=400.).contains(&self.blur)
            && (self.saturation as f32).is_finite()
            && (self.brightness as f32).is_finite()
            && (self.edge as f32).is_finite()
    }

    pub fn from_panel(force_blur: bool, dark: bool, tint: Option<Rgba>) -> Self {
        let (blur, saturation, brightness, tone) = frost_tone(force_blur, dark);
        Self {
            blur,
            saturation,
            brightness,
            tone: packed(tone, 1.),
            darken: 0,
            tint: packed(tint.unwrap_or([0.; 4]), 1.),
            edge: 0.,
        }
    }
}

pub const FADE_LEVELS: [f32; 32] = [
    1.,
    0.9939991,
    0.98986334,
    0.9839705,
    0.97371566,
    0.9578853,
    0.94359815,
    0.92174435,
    0.8932198,
    0.8596177,
    0.81675625,
    0.76926523,
    0.71251494,
    0.6503136,
    0.5860215,
    0.51709974,
    0.45049283,
    0.38620073,
    0.3219086,
    0.26139984,
    0.20758662,
    0.16472521,
    0.12564716,
    0.095347136,
    0.069154054,
    0.051433694,
    0.04286141,
    0.03428913,
    0.025716847,
    0.017144565,
    0.008572282,
    0.,
];

pub fn fade_level(edge: f32, down: f32, height: f32) -> f32 {
    if edge == 0. {
        return 1.;
    }
    let left = if edge > 0. { height - down } else { down };
    let at = (1. - left / edge.abs()).clamp(0., 1.) * (FADE_LEVELS.len() - 1) as f32;
    let low = (at as usize).min(FADE_LEVELS.len() - 2);
    FADE_LEVELS[low] + (FADE_LEVELS[low + 1] - FADE_LEVELS[low]) * (at - low as f32)
}

pub fn frost_step(sigma: f32) -> f32 {
    let mut step = 1.;
    while sigma / step >= 4. && step < 32. {
        step *= 2.;
    }
    step
}

pub fn baked_rim_stops(panel: BoxShape, radius: f64, dark: bool) -> Option<[(f32, Rgba); 4]> {
    let height = panel.frame.height;
    if panel.frame.width <= 1. || height <= 1. {
        return None;
    }
    let edge = (radius / height).min(0.5);
    let share = radius / (2. * radius + 1.);
    let (top, bottom) = if dark { (0.22, 0.06) } else { (0.9, 0.35) };
    Some(
        [(0., 0.), (edge, share), (1. - edge, 1. - share), (1., 1.)].map(|(at, progress)| {
            (at as f32, [1., 1., 1., top + (bottom - top) * progress])
        }),
    )
}

pub fn rounded_contour(shape: BoxShape, inset: f64, emit: impl FnMut(u8, &[f64])) {
    let frame = shape.frame;
    let bounds = loom_vectors::geometry::Rect {
        x: frame.x + inset,
        y: frame.y + inset,
        width: frame.width - 2. * inset,
        height: frame.height - 2. * inset,
    };
    let radii = shape.radii.map(|r| (f64::from(r) - inset).max(0.));
    loom_vectors::geometry::contour(bounds, radii, 0.5522847498, emit);
}

pub fn frost_tone(force_blur: bool, dark: bool) -> (f64, f64, f64, Rgba) {
    if force_blur {
        if dark {
            (30., 0.87, 0., [0.23, 0.23, 0.23, 0.46])
        } else {
            (30., 0.19, 0., [0.98, 0.98, 0.98, 0.795])
        }
    } else if dark {
        let gray = f64::from(0x60) / 255.;
        (5.5, 1.12, 0., [gray, gray, gray, 0.4])
    } else {
        (5.5, 1.19, 0.055, [1., 1., 1., 0.365])
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PanelLook {
    pub dark: bool,
    pub fill: Rgba,
    pub lens_tint: Option<Rgba>,
    pub frost: Frost,
    pub glass: Glass,
}

fn channel(value: f64) -> f64 {
    if value.is_nan() {
        0.
    } else {
        value.clamp(0., 1.)
    }
}

impl Panel {
    pub fn resolve(
        self,
        theme: &Theme,
        mut shape: BoxShape,
        base_tint: Option<Rgba>,
        program: TableRange,
    ) -> PanelLook {
        let dark = match self.appearance {
            Appearance::System => theme.dark,
            Appearance::Light => false,
            Appearance::Dark => true,
            Appearance::Chrome => {
                let [r, g, b, _] = theme.token("background");
                0.2126 * r + 0.7152 * g + 0.0722 * b < 0.5
            }
        };
        let radius = self.radius.filter(|v| !v.is_nan());
        if radius.is_some() || shape.radii == [0.; 4] {
            let limit = shape.frame.width.min(shape.frame.height).max(0.) / 2.;
            shape.radii = [radius.unwrap_or(16.).clamp(0., limit) as f32; 4];
            shape.smooth = false;
        }
        let strength = self.tint_alpha.filter(|v| !v.is_nan()).map(channel);
        let own = self.tint.map(|rgba| {
            let mut tint = rgba.map(channel);
            if !self.custom_tint
                && let Some(alpha) = strength
            {
                tint[3] = alpha;
            }
            tint
        });
        let alpha = strength.unwrap_or(0.3);
        let shown = own.or_else(|| base_tint.map(|[r, g, b, _]| [r, g, b, alpha]));
        let lens_tint = if self.clear { own } else { shown };
        let fill = loom_runtime::display::glass_fill(theme, dark, shown, alpha, self.reduce_transparency);
        let tint = if self.force_blur {
            own.filter(|_| self.custom_tint)
        } else {
            shown
        };
        let frost = Frost::from_panel(self.force_blur, dark, tint);
        let opaque = self.force_blur && tint.is_some_and(|c| c[3] >= 1.);
        let border = self.border.unwrap_or(true);
        let panel = Quad {
            shape,
            color: if opaque { frost.tint } else { packed(fill, 1.) },
            border: if border { 0.5 } else { 0. },
            border_color: if !border {
                0
            } else if dark {
                packed([1., 1., 1., 0.12], 1.)
            } else {
                packed([0., 0., 0., 0.06], 1.)
            },
            gradient: None,
        };
        let glass = Glass {
            panel,
            program: if self.force_blur || self.reduce_transparency {
                TableRange::default()
            } else {
                program
            },
            shadow: self.shadow.unwrap_or(true),
            frost: (!opaque && !self.reduce_transparency).then_some(frost),
        };
        PanelLook {
            dark,
            fill,
            lens_tint,
            frost,
            glass,
        }
    }
}

impl Glass {
    pub fn shadow(self) -> Option<Shadow> {
        self.shadow.then_some(Shadow {
            shape: self.panel.shape,
            offset: [0., 1.],
            blur: 6.,
            spread: 0.,
            inset: false,
            color: packed([0., 0., 0., 0.12], 1.),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::baked_rim_stops;
    use crate::{Frame, list::BoxShape};

    #[test]
    fn baked_rim_stops_match_radius_and_favor_top_highlight() {
        let narrow = BoxShape {
            frame: Frame { width: 15., height: 88., ..Default::default() },
            radii: [7.5; 4],
            smooth: false,
        };
        let light = baked_rim_stops(narrow, 8., false).unwrap();
        assert_eq!(light[1].0, (8.0_f64 / 88.) as f32);
        assert_eq!(light[2].0, (1.0_f64 - 8. / 88.) as f32);
        assert!(light[0].1[3] > light[3].1[3]);
        let dark = baked_rim_stops(narrow, 8., true).unwrap();
        assert!(dark[0].1[3] > dark[3].1[3] && dark[0].1[3] < light[0].1[3]);
        let tiny = BoxShape {
            frame: Frame { width: 1., height: 64., ..Default::default() },
            radii: [0.; 4],
            smooth: false,
        };
        assert!(baked_rim_stops(tiny, 8., false).is_none());
    }
}
