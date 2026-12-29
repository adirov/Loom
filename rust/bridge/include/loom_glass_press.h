#ifndef LOOM_GLASS_PRESS_H
#define LOOM_GLASS_PRESS_H

#include "loom_bridge.h"

typedef struct { double x, y; } LoomPressPoint;
typedef struct { double width, height; } LoomPressSize;
typedef struct { double x, y, width, height; } LoomPressRect;
typedef struct { double response, damping; } LoomPressSpring;
typedef struct {
    double target;
    LoomPressSpring spring;
    double startTime, startValue, startVelocity;
    bool direct;
    double quantum, endAge;
} LoomPressSpringValue;

double loom_glass_spring_value(LoomPressSpringValue value, double time, bool stepped, int64_t steps);
double loom_glass_spring_raw(LoomPressSpringValue value, double time, bool stepped, int64_t steps);
bool loom_glass_spring_ended(LoomPressSpringValue value, double time, bool stepped, int64_t steps);
double loom_glass_spring_velocity(LoomPressSpringValue value, double time);
LoomPressSpringValue loom_glass_spring_retarget(LoomPressSpringValue value, double target, LoomPressSpring spring, double time, double quantum);
LoomPressSpringValue loom_glass_spring_set(LoomPressSpringValue value, double x, double velocity, double time);
double loom_glass_spring_displacement(LoomPressSpringValue value, double age);
bool loom_glass_spring_settled(LoomPressSpringValue value, double time, double epsilon);

typedef struct {
    LoomPressSpringValue scale;
    bool pressed;
    double pressTime, releaseTime, shownFrom, clockOrigin, pressLeak, releaseLeak;
    LoomPressPoint pointer, pressPoint;
    LoomPressSpringValue glowScale, glowOp, glowRise, bigOp, glowX, glowY;
    bool dragGlow, droppedOnRelease;
    LoomPressSpringValue pressedScaleSpring;
} LoomPressMotion;
typedef struct {
    LoomPressSpring spring;
    double pressedScale, target, period, distance, velocity;
} LoomPressTiming;
typedef struct {
    double pressedScale, glowLevel, bigGlowLevel, glowBaseSize, glowLimit, period;
    bool glowIsWhite, presentationLeaks, live;
} LoomPressDisplay;
typedef struct {
    double scale;
    LoomPressPoint center;
    double size, baseSize, limit;
    bool white;
    double opacity, bigOpacity;
    bool active;
} LoomPressState;

LoomPressMotion loom_glass_press_initial(void);
LoomPressMotion loom_glass_press_begin(LoomPressMotion motion, LoomPressPoint point, double time, LoomPressTiming timing, double lead, bool instant);
LoomPressMotion loom_glass_press_drag(LoomPressMotion motion, LoomPressPoint point, double time, double distance);
LoomPressMotion loom_glass_press_end(LoomPressMotion motion, LoomPressPoint point, double time, LoomPressTiming timing, double cutoff);
LoomPressState loom_glass_press_state(LoomPressMotion motion, double time, LoomPressDisplay display);
double loom_glass_press_cutoff(double width);
double loom_glass_press_side(double width, double height);
double loom_glass_press_scale(double width, double height);
LoomPressPoint loom_glass_press_levels(double width);
LoomPressPoint loom_glass_press_shadow(double side);
LoomPressSize loom_glass_lens_source(LoomPressRect lens, double scale);
LoomPressSize loom_glass_tab_source(LoomPressRect lens, LoomPressSize stretch, LoomPressSize canvas, double scale);

typedef struct { double scaleX, scaleY, tx, ty; } LoomGlassTouchStretch;

LoomGlassTouchStretch loom_glass_touch_stretch(double width, double height, double x, double y, double lift);
LoomGlassTouchStretch loom_glass_bar_stretch(double width, double height, double start_x, double start_y, double x, double y);

typedef struct { LoomPressRect frame; double textWidth, next; } LoomSegmentPill;
typedef struct {
    double height, inset, padding, gap, pillHeight, liftX, liftY, displacement;
} LoomSegmentMetrics;

uint8_t loom_glass_segment_name(const uint8_t *_Nonnull bytes, size_t count);
LoomSegmentMetrics loom_glass_segment_metrics(uint8_t kind);
LoomSegmentPill loom_glass_segment_pill(uint8_t kind, double x, double advance);
double loom_glass_segment_width(uint8_t kind, double next, bool empty);
LoomPressRect loom_glass_segment_pressed(uint8_t kind, LoomPressRect frame, intptr_t index, intptr_t selected, size_t count);
LoomPressRect loom_glass_segment_lifted(uint8_t kind, LoomPressRect frame);
double loom_glass_segment_distance(LoomPressRect frame, double x);
LoomPressPoint loom_glass_segment_anchor(uint8_t kind, LoomPressRect slot);
LoomPressRect loom_glass_segment_slot(uint8_t kind, bool first, LoomPressRect prior, bool last, LoomPressRect frame, double width);
LoomPressRect loom_glass_segment_text(uint8_t kind, LoomPressRect frame, double width);

#endif
