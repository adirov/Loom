macro_rules! numbers {
    ($($variant:ident $name:literal = $default:literal,)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Number {
            $($variant,)*
        }

        impl Number {
            pub const ALL: &[Number] = &[$(Number::$variant,)*];

            pub const fn name(self) -> &'static str {
                match self {
                    $(Number::$variant => $name,)*
                }
            }

            pub const fn server_default(self) -> f64 {
                match self {
                    $(Number::$variant => $default,)*
                }
            }

            pub fn from_name(name: &str) -> Option<Number> {
                match name {
                    $($name => Some(Number::$variant),)*
                    _ => None,
                }
            }
        }
    };
}

numbers! {
    AberrationAmount "AberrationAmount" = 0.0,
    AberrationAngle "AberrationAngle" = 0.0,
    AberrationHeight "AberrationHeight" = 20.0,
    AberrationOffset "AberrationOffset" = 0.0,
    BleedAmount "BleedAmount" = 400.0,
    BleedBlurRadius "BleedBlurRadius" = 100.0,
    BleedColorMatrixBlack "BleedColorMatrixBlack" = 0.0,
    BleedColorMatrixSaturation "BleedColorMatrixSaturation" = 1.0,
    BleedColorMatrixWhite "BleedColorMatrixWhite" = 1.0,
    BleedDarkenBlend "BleedDarkenBlend" = 0.0,
    BleedDistance0 "BleedDistance0" = -400.0,
    BleedDistance1 "BleedDistance1" = -42.0,
    BleedHeight "BleedHeight" = 500.0,
    BleedOpacity "BleedOpacity" = 0.2,
    BlurDistance0 "BlurDistance0" = -450.0,
    BlurDistance1 "BlurDistance1" = -3.0,
    BlurDistance2 "BlurDistance2" = 0.0,
    BlurDistance3 "BlurDistance3" = 0.0,
    BlurFillBlurRadius "BlurFillBlurRadius" = 0.0,
    BlurFillDarkenOpacity "BlurFillDarkenOpacity" = 0.0,
    BlurFillLightenOpacity "BlurFillLightenOpacity" = 0.0,
    BlurFillNormalOpacity "BlurFillNormalOpacity" = 0.0,
    BlurOpacity0 "BlurOpacity0" = 1.0,
    BlurOpacity1 "BlurOpacity1" = 0.1,
    BlurOpacity2 "BlurOpacity2" = 0.1,
    BlurOpacity3 "BlurOpacity3" = 0.4,
    BlurRadius "BlurRadius" = 30.0,
    Clamp "Clamp" = 0.0,
    ClampPreserveHue "ClampPreserveHue" = 0.0,
    FaceColorMatrixBlack "FaceColorMatrixBlack" = 0.0,
    FaceColorMatrixMaxLuma "FaceColorMatrixMaxLuma" = 1.0,
    FaceColorMatrixMaxLumaSdr "FaceColorMatrixMaxLumaSDR" = 1.0,
    FaceColorMatrixSaturation "FaceColorMatrixSaturation" = 1.0,
    FaceColorMatrixWhite "FaceColorMatrixWhite" = 1.0,
    FaceOpacity "FaceOpacity" = 1.0,
    InnerRefractionAmount "InnerRefractionAmount" = -150.0,
    InnerRefractionHeight "InnerRefractionHeight" = 60.0,
    KeyFillHighlightAmount "KeyFillHighlightAmount" = 0.0,
    KeyFillHighlightAngle "KeyFillHighlightAngle" = 0.0,
    KeyFillHighlightColorBias "KeyFillHighlightColorBias" = 0.0,
    KeyFillHighlightEffectOffset "KeyFillHighlightEffectOffset" = 0.0,
    KeyFillHighlightHeight "KeyFillHighlightHeight" = 0.0,
    KeyFillHighlightSpread "KeyFillHighlightSpread" = 0.0,
    KeyFillHighlightSpreadSdr "KeyFillHighlightSpreadSDR" = 0.0,
    MaxHeadroom "MaxHeadroom" = 1.2,
    OuterRefractionAmount "OuterRefractionAmount" = 100.0,
    OuterRefractionHeight "OuterRefractionHeight" = 50.0,
    RefractionDistance0 "RefractionDistance0" = -11.0,
    RefractionDistance1 "RefractionDistance1" = -3.0,
    RefractionOpacity "RefractionOpacity" = 0.75,
    RingShadowBlurRadius "RingShadowBlurRadius" = 0.0,
    RingShadowMask "RingShadowMask" = 1.0,
    RingShadowOffset "RingShadowOffset" = 0.0,
    RingShadowOpacity "RingShadowOpacity" = 0.0,
    RingShadowStrokeWidth "RingShadowStrokeWidth" = 0.0,
    SdrGradientDistance0 "SDRGradientDistance0" = -2.5,
    SdrGradientDistance1 "SDRGradientDistance1" = -1.5,
    SdrHoldingToneEnabled "SDRHoldingToneEnabled" = 0.0,
    SdrHoldingToneWhite "SDRHoldingToneWhite" = 0.97,
    SdrShadowOpacity "SDRShadowOpacity" = 0.0,
    ShadowAmount "ShadowAmount" = 200.0,
    ShadowBlurRadius "ShadowBlurRadius" = 25.0,
    ShadowColorMatrixBlack "ShadowColorMatrixBlack" = 0.0,
    ShadowColorMatrixSaturation "ShadowColorMatrixSaturation" = 1.0,
    ShadowColorMatrixWhite "ShadowColorMatrixWhite" = 1.0,
    ShadowDistanceOffset "ShadowDistanceOffset" = -50.0,
    ShadowHeight "ShadowHeight" = 250.0,
    ShadowOpacity "ShadowOpacity" = 1.0,
    ShadowRadius "ShadowRadius" = 25.0,
    ShadowVibrancyContribution "ShadowVibrancyContribution" = 1.0,
    BackdropClarity "BackdropClarity" = 0.0,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Numbers {
    values: [f64; Number::ALL.len()],
    mask: [u64; 2],
}

impl Default for Numbers {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl Numbers {
    pub const EMPTY: Self = Self {
        values: [0.; Number::ALL.len()],
        mask: [0; 2],
    };

    pub fn packed(&self) -> (&[f64], [u64; 2]) {
        (&self.values, self.mask)
    }

    pub fn from_packed(values: &[f64], mask: [u64; 2]) -> Option<Self> {
        let mut numbers = Self::default();
        numbers
            .values
            .copy_from_slice(values.get(..Number::ALL.len())?);
        numbers.mask = mask;
        Some(numbers)
    }

    pub fn get(&self, number: Number) -> Option<f64> {
        let i = number as usize;
        (self.mask[i / 64] & (1 << (i % 64)) != 0).then_some(self.values[i])
    }

    pub const fn put(&mut self, number: Number, value: f64) {
        let i = number as usize;
        self.mask[i / 64] |= 1 << (i % 64);
        self.values[i] = value;
    }

    pub fn set(&mut self, number: Number, value: impl Into<Option<f64>>) {
        if let Some(value) = value.into() {
            self.put(number, value);
        } else {
            let i = number as usize;
            self.mask[i / 64] &= !(1 << (i % 64));
            self.values[i] = 0.;
        }
    }

    pub fn set_named(&mut self, name: &str, value: impl Into<Option<f64>>) {
        if let Some(number) = Number::from_name(name) {
            self.set(number, value);
        }
    }
}
