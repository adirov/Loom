mod answers;
pub(crate) use answers::Answers;
mod signs;
pub use signs::Sign;
pub(crate) use signs::Signs;
mod counters;
mod cube;
pub(crate) use cube::Cubes;
pub(crate) use counters::Counters;
mod image_fade;
pub(crate) use image_fade::ImageFades;
mod swaps;
pub use swaps::{Edge, Motion as SwapMotion, Swap, SwapMove, SwapPart, SwapPose};
pub(crate) use swaps::{Swaps, Watched};
mod text_morph;
pub use text_morph::{TextMorph, GlyphPose};
pub(crate) use text_morph::TextMorphs;
mod text_path;
pub use text_path::TextPath;
pub(crate) use text_path::TextPaths;
mod text_roll;
pub use text_roll::TextRoll;
pub(crate) use text_roll::TextRolls;
mod fill_blur;
pub use fill_blur::FillBlur;
pub(crate) mod pointer_tilt;
mod voice_blob;
pub mod glass_wave;
mod fire_timer;
mod code_digits;
pub use code_digits::{CodeFieldDigit, CodeFieldSample};
pub(crate) use code_digits::DecimalCharacters;
mod color_picker;
mod radial;
pub use radial::PlacedIcon;
mod checkmark;
mod morphology;
pub use morphology::{AlphaFilter, Morphology};
mod ink;
pub use ink::{InkPlan, InkStep};
mod backdrop;
pub use backdrop::{BackdropFilter, Cover, Fade};
pub use effects::Replicas;
mod pie;
pub use pie::PieLabels;
mod chart;
pub(crate) use chart::StepScales;
pub(crate) mod chart_loading;
pub use loom_vectors::path::Path as PathData;
pub use chart::{ChartMark, ChartPlot, ChartSelection, ChartSeriesStyle, ChartSource, ChartStage};
mod affine;
mod flight;
mod row_flight;
pub(crate) use row_flight::RowFlight;
mod matched;
pub(crate) use matched::Matches;
pub use flight::FlightGroup;
mod effects;
mod element_transition;
pub(crate) use element_transition::Entrances;
pub use element_transition::{Departure, ExitGroups, ExitPlacementSample, ExitSample, ExitShadowSample, ExitSource};
pub use keyframes::{ExitOpacity, ExitScale};
pub(crate) use element_transition::Partings;
pub use motion::{ExitColor, ExitSlides, Slid};
pub use voice_blob::LeavingWave;
mod keyframes;
mod loops;
pub use loops::{Loop, LoopPart};
mod letters;
pub use letters::ShownLetters;
mod rect_mask;
mod list;
mod motion;
mod mask;
mod glass;
pub use glass::{GlassStyle, GlassTints, glass_fill};
pub use mask::{MaskBand, MaskOperand};
mod paint;
mod scene;
mod scroll_path;
pub(crate) use scroll_path::PathShift;
pub use scroll_path::ScrollPath;
pub(crate) use scene::sprite::Note as SpriteNote;
pub(crate) use scene::physics::events::{Heard as PhysicsHeard, advance as advance_physics};
mod linear_bar;
mod slider;
mod segments;
pub use segments::SegmentTitles;
mod segment_icons;
pub use segment_icons::SegmentIcon;
mod tab_group;
pub use tab_group::TabLook;
pub(crate) use tab_group::Tabs;
mod toggle;
mod infinite;
mod spinner;
mod outline;
pub use outline::{Outline, PathSource};
mod sparks;
mod media_dust;
pub use media_dust::Speck;
mod shader;
mod shimmer;
mod space;
mod theme;
mod defaults;
mod depth;
mod naps;
pub(crate) use naps::Naps;
pub(crate) use defaults::Defaults;
pub(crate) mod timing;
mod update;
mod view_clock;
mod wallpaper;

pub use affine::Affine;
pub use effects::{Shape, Shades, Cap, Join, MaskKind, Mixing};
pub(crate) use effects::Effects;
pub use motion::{Shown, ShownShadow, Stage, Tone, Turn};
pub(crate) use motion::{FRAME, Movers};
pub(crate) use list::{Reach, crossing};
pub use list::{Display, DisplayLayer, Grid, Op};
pub use paint::{Paint, Pose};
pub(crate) use scene::game_art::GameQueries;
pub use scene::{
    Command, Effect, GradientShape, Scene, SceneGradient, Shell, Step, Stroke,
};
pub(crate) use scene::EffectTable;
pub use shader::{
    SceneShader, ShaderArguments, ShaderGlyphAtlas, ShaderInstance, ShaderPass, ShaderTexture, TextureFilter, TextureSource, TextureWrap,
    effect_reach,
};
pub use space::GradientSpace;
pub(crate) use space::GradientSpaces;
pub use theme::{Ink, Rgba, Theme};
pub use timing::MotionLimits;
pub use wallpaper::{HostWallpaper, Pattern, Pixels};

impl crate::layout::page::PageLayout {
    pub fn displaces_backdrop(&self, element: u32) -> bool {
        self.effects.get(&element).is_some_and(|fx| fx.bends_below)
    }

    pub fn vector_trim(&self, element: u32) -> Option<[f64; 2]> {
        self.movers.shown(element).and_then(|shown| shown.trim)
            .or_else(|| self.effects.get(&element)?.line().trim)
    }

    pub fn moving_corners(&self, element: u32) -> Option<([f64; 4], bool)> {
        let motion::Radii { values, smooth } = match self.matching.arriving_corners(element) {
            Some(corners) => corners,
            None => self.movers.shown(element)?.corners(),
        };
        Some((values, smooth))
    }
}
