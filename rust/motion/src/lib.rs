#![forbid(unsafe_code)]

mod code_digit;
pub mod counter_roll;
mod counter_text;
mod curve;
mod fire_timer;
mod frame_source;
mod geometry;
mod gesture;
mod glide;
mod keyframes;
mod linear;
mod media_clock;
mod momentum;
mod navigation;
mod number;
mod press;
mod radial;
mod ring;
mod rubber_band;
mod spring;
pub mod surface;
mod swipe;
mod swipe_layout;
mod text_roll;

pub use code_digit::{CodeDigit, CodeDigitCells, CodeDigitMotion, CodeDigitPose};
pub use counter_roll::{COUNTER_ROLL, ContentPose, CounterGlyph, CounterLine, CounterRoll};
pub use counter_text::{CounterMatch, CounterSegment, digit, is_format, is_nondecreasing, numeric_value, segments};
pub use curve::{Curve, CurveKind, Preset, SpringCurve, Timing, TimingCurve, bezier};
pub use fire_timer::{
    Countdown, FireTimer, FireTimerBlend, FireTimerEvents, FireTimerGeometry, FireTimerSpark,
    FireTimerSparksSimulation, FireTimerWake, PaceInput, Spark, fire_angle, fire_delay,
    fire_longitude, fire_share, spark_diameter, sparks,
};
pub use frame_source::{
    FRAME_RATES, FrameAsk, FrameInfo, FrameKey, FramePixels, FrameShown, FrameStore, MAX_BATCH_FRAMES, MAX_BATCH_STEP,
    MAX_FRAME_BYTES, MAX_FRAME_INDEX, MAX_FRAME_SIDE, MAX_KEY_BYTES, frame_key, Reel, MAX_ROW_BYTES, SHOWN_RATE, STORE_BYTES,
};
pub use geometry::{Insets, Point, Rect, Size};
pub use gesture::{
    AxisFilter, AxisMode, Consumed, GestureVelocity, Phase, ScrollEvent, TrackpadGesture, TrackpadTick, VelocityFilter,
};
pub use glide::{Edges, GlideFrames, GlidePlan, GlideSamples};
pub use keyframes::{
    KeyframeClock, KeyframeOptions, KeyframeTimeline, KeyframeWarp, Property, Segment, Segments, Track, folds_offset,
};
pub use linear::{
    Align, LinearGeometry, LinearGlide, LinearOptions, LinearParts, LinearPlayback, LinearStep, Playback, Range,
};
pub use media_clock::{MediaClock, MediaEvent, MediaShown, MediaSource, MediaTimeline};
pub use momentum::{Momentum, MomentumInput};
pub use navigation::{Flight, Jump, NavigationPlan, REVEAL_DURATION, clamped, slide_curve};
pub use press::{
    PRESS_DURATION, PressFade, PressScale, PressTransform, RIPPLE_FADE, RIPPLE_GROWTH, RippleWave, fade_duration,
    press_remaining,
};
pub use placement::{ripple_frame, ripple_radius};
pub use radial::{
    BodyKey, Content, Frame, Frames, Glyph, RadialProgress, RadialProgressGlyphGeometry, RadialProgressSegment,
    RadialState, RingKey, RingPicture, Spin, SpinChange, SpinState,
};
pub use ring::{FlowCache, FlowMeasure, FlowPath, RingCurve, RingMotion, RingTrack};
pub use rubber_band::{BandGeometry, RubberBand};
pub use spring::{Spring, SpringStep};
pub use swipe::{SwipeButton, SwipeGeometry, SwipeMotion, SwipeParameters, SwipeSpring, SwipeState, is_sideways};
pub use swipe_layout::{
    ButtonFrame, ButtonLabel, SwipeHeader, SwipeIcon, SwipeLayout, SwipeMetrics, icon_plays, icon_plays_in,
};
pub use text_roll::RollingDigit;

pub mod directional_slide;
pub mod effects;
pub mod follow;
pub mod letter_morph;
pub mod menu;
pub mod menu_bubble;
pub mod modal;
pub mod pages;
pub mod placement;
pub mod policy;
pub mod scale;
pub mod scheduler;
pub mod scroll_bend;
pub mod text_stream;
pub mod transforms;
pub mod swipe_scene;
pub mod layer_motion;
pub mod element_transition;
pub mod exit_order;
pub mod retiring;
pub mod split;
