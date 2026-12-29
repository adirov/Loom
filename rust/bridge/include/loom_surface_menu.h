#ifndef LOOM_SURFACE_MENU_H
#define LOOM_SURFACE_MENU_H
#include "loom_bridge.h"

typedef struct {
    double x, y;
} LoomMenuMotionPoint;
typedef struct {
    double width, height;
} LoomMenuMotionSize;
typedef struct {
    LoomMenuMotionPoint origin;
    LoomMenuMotionSize size;
} LoomMenuMotionRect;
typedef struct {
    double dampingRatio, response;
} LoomMenuMotionSpring;
typedef struct {
    double delay, amplitude, duration;
    LoomMenuMotionSpring kick, settle;
} LoomMenuMotionKick;
typedef struct {
    double speed;
    LoomMenuMotionSpring mainEjectSpring, mainAbsorbSpring;
    double startingShapeRatio, growingIntermediateShapeRatio, cornerRadiusDelay;
    LoomMenuMotionSpring cornerRadiusSpring;
    double cornerRadiusReach, cornerRadiusReopenDelay;
    LoomMenuMotionSpring cornerRadiusRestartSpring;
    double gaussianRadius;
    LoomMenuMotionSpring smoothOnSpring, smoothOffSpring;
    double smoothOffDelayEject, smoothOffDelayAbsorb, contentBlurRadius;
    LoomMenuMotionSpring contentFadeSpring, dismissFadeSpring;
    double blurOutMinScale, blurOutMaxScale, blurOutScaleFromHeight, blurOutScaleHeightSpan, lensBlurRadius;
    LoomMenuMotionSpring blurOutSpring, blurInSpring;
    double blurInDelayEject, blurInDelayAbsorb, lensDisplacement, lensDisplacementSide;
    LoomMenuMotionSpring lensOnSpringEject, lensOnSpringAbsorb;
    double lensOnDelayEject;
    LoomMenuMotionSpring lensOffSpringEject, lensOffSpringAbsorb;
    double lensOffDelayEject, lensOffDelayAbsorb;
    LoomMenuMotionKick kickEjectee, kickAbsorbee, kickSource;
    LoomMenuMotionSpring kickCarrySpring, sourceKickCarrySpring;
    double kickFullHeight, kickMinimumHeight;
} LoomMenuMotionMorphSettings;
typedef struct {
    double pressDelay, holdDelay, triggerDelay, reducedTriggerDelay, pressGrowth;
    LoomMenuMotionSpring pressSpring, releaseSpring, glowInSpring, glowOutSpring;
    double haloScale, haloReleaseScale, rowHeight;
    LoomMenuMotionSize rowInset;
    double highlightRadius, highlightDelay;
    LoomMenuMotionSpring highlightFadeSpring, highlightSlideSpring;
    double dragSlop, outsideTapLimit, stretchMargin, stretchRange, stretchTravel, stretchLead, stretchVelocitySmoothing;
    LoomMenuMotionSpring stretchDragSpring, stretchTrackSpring, stretchReleaseSpring;
    double sourceStretchSlack, sourceStretchRange;
    LoomMenuMotionSpring sourceStretchSpring, sourceStretchReleaseSpring;
    double touchGlowSize, touchGlowLateSize, touchGlowOpacity, touchGlowLateOpacity, touchGlowLateDelay;
    LoomMenuMotionSpring touchGlowLateSpring;
    LoomMenuMotionPoint captionOpeningFade, captionClosingFade;
    double captionRate;
    LoomMenuMotionSpring reducedMenuInSpring, reducedSourceOutSpring, reducedMenuOutSpring, reducedSourceInSpring;
} LoomMenuMotionMenuSettings;
typedef struct {
    double value, velocity, target;
    LoomMenuMotionSpring spring;
} LoomMenuMotionValue;
typedef struct {
    double at, target;
    LoomMenuMotionSpring spring;
} LoomMenuMotionChange;
typedef struct {
    LoomMenuMotionValue current;
    LoomMenuMotionChange changes[2];
    uint8_t count;
} LoomMenuMotionChannel;
typedef struct {
    LoomMenuMotionKick kick;
    double start, weight;
    bool source;
} LoomMenuMotionImpulse;
typedef struct {
    LoomMenuMotionPoint center;
    LoomMenuMotionSize size;
    double radius, scale;
} LoomMenuMotionShape;
typedef struct {
    double progress;
    LoomMenuMotionShape shape, source;
    double kick, sourceKick, outlineBlur, lensScale, lensBlur, lensDepth, presence, retention, elevation;
} LoomMenuMotionMorphFrame;
typedef struct {
    LoomMenuMotionMorphSettings settings;
    LoomMenuMotionRect source, destination;
    double destinationRadius, time;
    bool presented;
    LoomMenuMotionValue progress, presence, retention, carried, sourceCarried;
    LoomMenuMotionChannel rounding, neck, defocus, lens, zoom;
    LoomMenuMotionImpulse impulses[2];
    uint8_t count;
} LoomMenuMotionMorph;
typedef struct {
    LoomMenuMotionMorphFrame morph;
    LoomMenuMotionSize stretch;
    LoomMenuMotionRect highlight;
    double highlightOpacity;
    LoomMenuMotionPoint touchGlowCenter;
    double touchGlowSize, touchGlowOpacity, pressGlow, haloScale, menuOpacity, sourceOpacity, menuContentOpacity, sourceContentOpacity, menuContentBlur, sourceContentBlur, captionOpacity;
    bool showsMenu, showsSource;
} LoomMenuMotionMenuFrame;
LoomMenuMotionMorphSettings loom_surface_morph_settings(void);
LoomMenuMotionMenuSettings loom_surface_menu_settings(void);
bool loom_surface_morph_settings_equal(LoomMenuMotionMorphSettings a, LoomMenuMotionMorphSettings b);
LoomMenuMotionValue loom_surface_spring_step(LoomMenuMotionValue v, double delta);
double loom_surface_spring_unit(LoomMenuMotionSpring spring, double time);
double loom_surface_kick(LoomMenuMotionKick kick, double time, double speed);
double loom_surface_kick_share(LoomMenuMotionMorphSettings settings, double height);
LoomMenuMotionRect loom_surface_shape_rect(LoomMenuMotionShape shape);
LoomMenuMotionPoint loom_surface_shape_content(LoomMenuMotionShape shape, double height, double lens);
double loom_surface_opacity(double value);
LoomMenuMotionMorph loom_surface_morph(LoomMenuMotionRect source, LoomMenuMotionRect destination, double radius, LoomMenuMotionMorphSettings settings, bool shown);
bool loom_surface_morph_rest(LoomMenuMotionMorph morph);
LoomMenuMotionMorph loom_surface_morph_present(LoomMenuMotionMorph morph, bool shown);
LoomMenuMotionMorph loom_surface_morph_advance(LoomMenuMotionMorph morph, double delta);
LoomMenuMotionMorphFrame loom_surface_morph_frame(LoomMenuMotionMorph morph);
typedef struct {
    double time;
    intptr_t highlightedRow, selection;
    bool touching, presented, opened, dismissed;
} LoomMenuMotionStatus;
LoomMenuMotionSpring loom_surface_scaled(LoomMenuMotionSpring spring, double factor);
LoomBridgeAnswer loom_surface_menu(LoomMenuMotionMorph morph, intptr_t count, bool reduced, LoomMenuMotionMenuSettings settings);
LoomBridgeAnswer loom_surface_menu_copy(uint64_t id);
bool loom_surface_menu_rest(uint64_t id);
LoomMenuMotionRect loom_surface_menu_rect(uint64_t id);
intptr_t loom_surface_menu_row(uint64_t id, LoomMenuMotionPoint point);
LoomMenuMotionStatus loom_surface_menu_step(uint64_t id, uint8_t action, LoomMenuMotionPoint point, intptr_t row, double delta);
LoomMenuMotionMenuFrame loom_surface_menu_frame(uint64_t id);
LoomMenuMotionMorph loom_surface_menu_morph(uint64_t id);
void loom_surface_menu_config(uint64_t id, LoomMenuMotionMenuSettings settings);

#endif
