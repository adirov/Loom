mod finite;
mod answers;
mod glass_pull;
pub(crate) use answers::Answers;
mod scroller;
pub use scroller::ScrollerFade;
pub(crate) use scroller::Scrollers;
mod concealed;
pub(crate) use concealed::Concealed;
pub use concealed::FlightCover;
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
pub use text_morph::TextMorph;
pub use crate::builtins::text::contains_right_to_left;
pub(crate) use text_morph::TextMorphs;
mod text_path;
pub use text_path::TextPath;
pub(crate) use text_path::TextPaths;
mod found;
pub use found::FoundMark;
pub(crate) use found::FoundMarks;
mod uncover;
pub(crate) use uncover::{Hidden, UncoveredTexts};
mod text_roll;
pub use text_roll::{RollTiming, TextRoll};
pub(crate) use text_roll::TextRolls;
mod fill_blur;
pub use fill_blur::FillBlur;
pub(crate) mod pointer_tilt;
mod voice_blob;
pub mod glass_wave;
mod fire_timer;
pub use fire_timer::{Marks as FireTimerMarks, Motion as FireTimerMotion, Timer as FireTimerStyle};
mod code_digits;
pub use code_digits::{CodeFieldDigit, CodeFieldSample};
pub(crate) use code_digits::DecimalCharacters;
mod token_field;
pub use token_field::{TokenChip, TokenFieldSample};
mod color_picker;
pub use color_picker::RGB as PickerRGB;
mod radial;
mod remembered;
pub(crate) use remembered::View;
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
pub use pie::{BadgeSpan, PieBubble, PieLabels, PieTextLayout, PieParticle, PieParticlePlacement, pie_particle_places};
mod chart;
pub(crate) use chart::StepScales;
pub(crate) mod chart_loading;
pub use loom_charts::Rect as ChartRect;
pub use loom_vectors::path::Path as PathData;
pub use chart::{
    ChartMark, ChartPlot, ChartSelection, ChartSeriesStyle, ChartSource, ChartStage,
    ChartTooltipInk, ChartTooltipMark,
};
mod affine;
mod flight;
mod row_flight;
mod row_moves;
pub(crate) use row_flight::RowFlight;
pub use row_flight::RowLabel;
mod matched;
pub(crate) use matched::Matches;
pub use flight::FlightGroup;
mod effects;
mod element_transition;
pub(crate) use element_transition::Entrances;
pub use element_transition::{Departure, ExitGroups, Exits, ExitPlacementSample, ExitSample, ExitShadowSample, ExitSource};
pub use keyframes::host as frame_plan;
pub use keyframes::{ExitOpacity, ExitScale, TextReveal};
pub(crate) use element_transition::Partings;
pub(crate) use row_moves::RowMoves;
mod row_slides;
pub use row_slides::RowSlide;
pub use motion::{ExitColor, ExitSlides, FadeTurn, Slid, SlidEdge, SlidSides, Uneven};
pub use voice_blob::{LeavingWave, VoiceBand, VoicePlayback};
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
pub mod picture_2d {
    pub use loom_scene_2d::{ChunkImage, Pixels};
}
mod scene;
pub use scene::physics::plans as physics_plans;
mod scroll_path;
mod pin_scroll;
pub use pin_scroll::{PinBounds, PinLayer, PinPlacement, PinPosition, PinScroll, PinSpan};
pub(crate) use scroll_path::PathShift;
pub use scroll_path::ScrollPath;
pub(crate) use scene::sprite::Note as SpriteNote;
pub(crate) use scene::physics::events::{Heard as PhysicsHeard, advance as advance_physics};
mod linear_bar;
mod slider;
mod segments;
pub use segments::SegmentTitles;
mod segment_lens;
pub use segment_lens::GlassTitles;
mod segment_icons;
pub use segment_icons::SegmentIcon;
mod tab_group;
mod thumb_lens;
pub use tab_group::{TabInk, TabLook, TabParts, TabPress};
pub(crate) use thumb_lens::ThumbLens;
pub use thumb_lens::{SwitchLook, ThumbGlass, ThumbLook};
pub(crate) use tab_group::Tabs;
mod toggle;
mod infinite;
pub use infinite::Endless;
pub use shimmer::{Light, Sweep};
mod spinner;
pub use spinner::Fin;
mod outline;
pub use outline::{Outline, PathSource};
mod sparks;
pub use sparks::ParticleLoop;
mod media_dust;
pub use media_dust::Speck;
mod shader;
mod shader_glide;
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
pub use motion::{PauseLoops, Shown, ShownShadow, Stage, Tone, Turn};
pub(crate) use motion::{FRAME, Movers};
pub(crate) use list::{Reach, crossing};
mod kept;
pub use kept::{KeptCommands, KeptRange};
pub use list::{Display, DisplayLayer, Grid, Op};
pub use paint::{Paint, Pose};
pub(crate) use scene::game_art::GameQueries;
pub use scene::game_art::images::{MapImages, TileImage};
pub use scene::{
    Command, Effect, GradientShape, PictureTurn, Scene, SceneGradient, Shell, Step, Stroke,
};
pub(crate) use scene::EffectTable;
pub use shader::{
    EffectFrames,
    SceneShader, ShaderArguments, ShaderGlyphAtlas, ShaderInstance, ShaderPass, ShaderPlacement, ShaderTexture, TextureFilter, TextureSource, TextureWrap,
    effect_reach, read_textures, scatter_dimensions, scatter_limit,
};
pub use space::GradientSpace;
pub(crate) use space::{GradientSpaces, Source as GradientSource};
pub use theme::{Ink, Rgba, Theme};
pub use timing::{MotionLimits, clamped as bezier_timing, input_curve, named_curve, named_timing};
pub use wallpaper::{HostWallpaper, Pattern, Pixels};

impl crate::layout::page::PageLayout {
    pub fn displaces_backdrop(&self, element: u32) -> bool {
        self.effects.get(&element).is_some_and(|fx| fx.bends_below)
    }

    pub fn vector_stroke(&self, element: u32) -> VectorStroke<'_> {
        let line = self.effects.get(&element).map(|effects| effects.line());
        let shown = self.movers.shown(element);
        let width = shown.and_then(|shown| shown.line_width);
        VectorStroke {
            moves: width.is_some() || shown.is_some_and(|shown| shown.phase.is_some()),
            trim: shown.and_then(|shown| shown.trim).or(line.and_then(|line| line.trim)),
            dash: line.map_or(&[], |line| &line.dash),
            phase: shown.and_then(|shown| shown.phase).or(line.map(|line| line.phase)).unwrap_or(0.0),
            width,
            cap: line.and_then(|line| line.cap),
            join: line.and_then(|line| line.join),
        }
    }

    pub fn moving_transform(&self, element: u32, frame: crate::model::Frame) -> Option<Affine> {
        self.movers.shown(element).map(|shown| self.turned(element, shown.turn, frame))
    }

    pub(crate) fn tilt_look(
        &self,
        element: u32,
        effects: Option<&Effects>,
        size: [f64; 2],
        scale: f64,
    ) -> Option<pointer_tilt::Look> {
        let tilt = effects?.tilt()?;
        let unit = effects
            .and_then(|fx| fx.anchor)
            .map_or([0.5; 2], |a| a.unit(self.layout.tree.n(element).has(crate::layout::tree::bit::RTL)));
        Some(self.tilts.look(element, tilt, size, scale, unit))
    }

    pub fn handed_track(&self, element: u32) -> Option<&Loop> {
        self.movers.looped(element).filter(|track| track.has(LoopPart::Matrix) || track.has(LoopPart::Mask))
    }

    pub fn slot_track(&self, element: u32, now: f64) -> Option<&Loop> {
        self.movers.looped(element).filter(|track| {
            (track.has(LoopPart::Turn) || track.has(LoopPart::Fade)) && track.progress(now).is_some()
        })
    }

    pub fn slot_sample(&self, element: u32, frame: crate::model::Frame, track: &Loop, progress: f64)
        -> Option<(loom_motion::transforms::Matrix, Option<f64>)>
    {
        use loom_motion::transforms::Matrix;
        let layer = if self.paints[element as usize].insets { self.layer(element, frame) } else { frame };
        let flips = self.pose(element).flips && self.layout.tree.n(element).has(crate::layout::tree::bit::RTL);
        let (turn, opacity) = track.slot_sample(progress, self.turn(element), flips)?;
        let t = self.turned(element, turn, layer);
        Some((Matrix([t.a, t.b, 0., 0., t.c, t.d, 0., 0., 0., 0., 1., 0., t.tx, t.ty, 0., 1.]), opacity))
    }

    pub fn mounted_transform(
        &self,
        element: u32,
        frame: crate::model::Frame,
        required: bool,
    ) -> Option<(Option<loom_motion::transforms::Matrix>, bool)> {
        self.mounted_pose(element, frame, required, false, None)
    }

    pub fn mounted_pose(
        &self,
        element: u32,
        frame: crate::model::Frame,
        required: bool,
        keyed: bool,
        plane: Option<loom_motion::transforms::Matrix>,
    ) -> Option<(Option<loom_motion::transforms::Matrix>, bool)> {
        use loom_motion::transforms::Matrix;
        let layer = if self.paints[element as usize].insets { self.layer(element, frame) } else { frame };
        let effects = self.effects.get(&element).map(std::sync::Arc::as_ref);
        let own = plane.or_else(|| self.movers.matrix(element, effects).copied());
        if required && own.is_none() {
            return None;
        }
        let look = self.tilt_look(element, effects, [layer.width, layer.height], self.layout.scale.max(1.));
        let visible = look.as_ref().is_none_or(|look| look.is_visible);
        let leaning = look.and_then(|look| look.matrix);
        let local = match (leaning, own) {
            (Some(leaning), Some(own)) => Some(leaning.concat(own)),
            (Some(m), None) | (None, Some(m)) => Some(m),
            (None, None) => None,
        };
        let projected = local.map(|m| {
            let [x, y] = self.pivot(element, layer);
            m.translated(-x, -y, 0.).concat(Matrix::IDENTITY.translated(x, y, 0.))
        });
        let pose = self.moving_transform(element, layer).filter(|_| keyed).or_else(|| self.turn_of(element, layer)).map(|t| {
            Matrix([t.a, t.b, 0., 0., t.c, t.d, 0., 0., 0., 0., 1., 0., t.tx, t.ty, 0., 1.])
        });
        let total = match (projected, pose) {
            (Some(projected), Some(pose)) => Some(projected.concat(pose)),
            (Some(m), None) | (None, Some(m)) => Some(m),
            (None, None) => None,
        };
        Some((total, visible))
    }

    pub fn moving_offset_delta(&self, element: u32) -> [f64; 2] {
        let Some(shown) = self.movers.shown(element) else { return [0.; 2] };
        let rest = self.pose(element).offset;
        [shown.turn.offset[0] - rest[0], shown.turn.offset[1] - rest[1]]
    }

    pub fn matched_offset_delta(&self, element: u32) -> [f64; 2] {
        self.matching.shift(element)
    }

    pub fn pointer_target(&self, element: u32) -> Option<[f64; 3]> {
        self.tilts.target_of(element)
    }

    pub fn moving_opacity(&self, element: u32) -> Option<f64> {
        self.movers.shown(element).map(|shown| shown.opacity)
    }

    pub fn shown_opacity(&self, id: crate::identity::InstanceId, time: f64) -> Option<f64> {
        let e = self.live(id)?;
        if let Some(opacity) = self.scroll_shift(e).and_then(|shift| shift.opacity) {
            return Some(opacity.clamp(0., 1.));
        }
        let shown = self.movers.keyed_opacity(&self.layout.tree, e, time).or_else(|| self.moving_opacity(e)).unwrap_or(self.paints[e as usize].opacity);
        Some(shown.clamp(0., 1.))
    }

    pub fn moving_corners(&self, element: u32) -> Option<([f64; 4], bool)> {
        let motion::Radii { values, smooth } = match self.matching.arriving_corners(element) {
            Some(corners) => corners,
            None => self.movers.shown(element)?.corners(),
        };
        Some((values, smooth))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VectorStroke<'a> {
    pub moves: bool,
    pub trim: Option<[f64; 2]>,
    pub dash: &'a [f64],
    pub phase: f64,
    pub width: Option<f64>,
    pub cap: Option<Cap>,
    pub join: Option<Join>,
}
