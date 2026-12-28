use super::{Rgba, Theme};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GlassTints {
    pub system: Option<Rgba>,
    pub light: Option<Rgba>,
    pub dark: Option<Rgba>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlassStyle {
    pub lens: bool,
    pub baked: bool,
    pub dark: bool,
    pub follows_system: bool,
    pub radius: Option<f64>,
    pub tint: Option<Rgba>,
    pub strength: f64,
    pub border: bool,
    pub shadow: bool,
    pub force_blur: bool,
    pub custom_tint: bool,
    pub clip: bool,
    pub clear: bool,
    pub outline_blur: Option<f64>,
    pub lens_depth: Option<f64>,
    pub elevation: Option<f64>,
    pub flatten: Option<f64>,
    pub clarity: Option<f64>,
}

impl GlassStyle {
    pub fn shown_tint(self, tints: GlassTints) -> Option<Rgba> {
        let base = if self.follows_system {
            tints.system
        } else if self.dark {
            tints.dark
        } else {
            tints.light
        };
        self.tint
            .or_else(|| base.map(|[r, g, b, _]| [r, g, b, self.strength]))
    }

    pub fn shared(mut self, other: Self) -> Self {
        let most = |a: Option<f64>, b: Option<f64>| a.into_iter().chain(b).reduce(f64::max);
        self.outline_blur = most(self.outline_blur, other.outline_blur);
        self.lens_depth = most(self.lens_depth, other.lens_depth);
        self.elevation = most(self.elevation, other.elevation);
        self.flatten = most(self.flatten, other.flatten);
        self.clarity = most(self.clarity, other.clarity);
        self
    }

    pub fn optics(self) -> [Option<u64>; 5] {
        [self.outline_blur, self.lens_depth, self.elevation, self.flatten, self.clarity]
            .map(|value| value.map(f64::to_bits))
    }

    pub(crate) fn shell(self, mut shell: super::Shell) -> super::Shell {
        if self.radius.is_some() || shell.radii == [0.; 4] {
            let limit = 0.5 * shell.frame.width.min(shell.frame.height).max(0.);
            shell.radii = [self.radius.unwrap_or(16.).clamp(0., limit); 4];
            shell.smooth = false;
        }
        shell
    }
}

pub fn glass_fill(
    theme: &Theme,
    dark: bool,
    shown: Option<Rgba>,
    alpha: f64,
    reduce_transparency: bool,
) -> Rgba {
    let color = shown.unwrap_or_else(|| theme.token("card"));
    let share = shown.map_or(alpha, |t| t[3]);
    let base = if dark { [0.17, 0.17, 0.18] } else { [1.; 3] };
    let mut fill = [0.; 4];
    for i in 0..3 {
        fill[i] = base[i] * (1. - share) + color[i] * share;
    }
    fill[3] = if reduce_transparency {
        1.
    } else if dark {
        0.94
    } else {
        0.97
    };
    fill
}

impl GlassStyle {
    pub(super) fn baked_fill(self, theme: &Theme) -> Rgba {
        let color = if self.dark && self.tint.is_none() {
            [0., 0., 0., 0.12 + self.strength * 0.6]
        } else {
            glass_fill(theme, self.dark, self.tint, self.strength, false)
        };
        color.map(|c| (c * 255.).round() / 255.)
    }
}

#[test]
fn baked_glass_quantizes_the_coat_and_uses_translucent_black_without_a_dark_tint() {
    let theme = Theme::standard(false);
    let mut style = GlassStyle {
        baked: true, lens: false, dark: true, follows_system: false, radius: Some(10.),
        tint: None, strength: 0.3, border: true, shadow: false, force_blur: false,
        custom_tint: false, clip: false, clear: false,
        outline_blur: None, lens_depth: None, elevation: None, flatten: None, clarity: None,
    };
    assert_eq!(style.baked_fill(&theme), [0., 0., 0., 77. / 255.]);
    style.tint = Some([36. / 255., 129. / 255., 204. / 255., 0.96]);
    assert_eq!(style.baked_fill(&theme), [36., 126., 198., 240.].map(|v| v / 255.));
    style.dark = false;
    style.tint = Some([0., 0., 0., 0.25]);
    assert_eq!(style.baked_fill(&theme), [191., 191., 191., 247.].map(|v| v / 255.));
}
