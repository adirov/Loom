#ifndef LOOM_SCROLL_H
#define LOOM_SCROLL_H
#include "loom_bridge.h"

typedef struct { double limit, length; bool top, bottom; } LoomScrollEdges;
typedef struct { double x, y, rawX, rawY, time; uint64_t phase, momentum; int64_t count; } LoomWheelSample;
typedef struct { double origin, velocity, by; bool place; } LoomWheelStep;
LoomBridgeAnswer loom_trackpad_new(LoomScrollEdges edges, double origin, double scale, LoomWheelSample event);
double loom_trackpad_origin(uint64_t id);
bool loom_trackpad_stretched(uint64_t id);
double loom_trackpad_velocity(uint64_t id);
void loom_trackpad_receive(uint64_t id, LoomWheelSample event, bool momentum);
LoomWheelStep loom_trackpad_step(uint64_t id, LoomScrollEdges edges, double origin, bool lift);
bool loom_trackpad_freezes(uint64_t id, double shown);
double loom_wheel_distance(double x, double y, bool precise, bool strip, double offset, double limit, bool horizontalOnly, bool passes, bool rtl, bool pager);

typedef struct { LoomBridgeAnswer plan; double anchor, velocity, finish, rest, bounce; } LoomGlideResult;
typedef struct { LoomScrollEdges track; double offset, delta, scale, now, timestamp; uint64_t phase; uint8_t action; } LoomStretchTick;
typedef struct { LoomBridgeAnswer state; double offset; } LoomStretchStep;
typedef struct { LoomGlideResult glide; LoomScrollEdges edges; double time, scale; } LoomStretchPlan;
LoomStretchStep loom_stretch_advance(uint64_t id, LoomStretchTick tick);
LoomStretchPlan loom_stretch_plan(uint64_t id);
bool loom_stretch_settling(uint64_t id);
bool loom_stretches(LoomScrollEdges track, double y);
bool loom_stretch_reaches(LoomScrollEdges track, double y);
double loom_stretch_held(LoomScrollEdges track, double y);
typedef struct { uint8_t steady, bouncing; } LoomGlideRebase;
double loom_glide_frame(double target, double now, double period);
bool loom_glide_blends(bool owned, intptr_t divisor, double period, bool tracking, double over);
bool loom_glide_matches(double moved, double requested, bool hasRequest);
double loom_glide_blend_start(double target, double period, intptr_t divisor, double now);
bool loom_glide_refresh(double now, double interval, double fraction, double until);
double loom_glide_reach(double travel, double speed, double interval, double remaining, bool forward);
bool loom_glide_shifted(double moved, double limit, double previous);
LoomGlideRebase loom_glide_rebase(double old, double next, double rest, double nextRest, double moved, bool lazy);
double loom_tracking_blend(double from, double begin, double duration, double now);
LoomGlideResult loom_glide_new(double time, double anchor, double velocity, LoomScrollEdges edges, double scale, double phase, double period);
LoomGlideResult loom_glide_translate(uint64_t id, double delta, double limit);
double loom_glide_offset(uint64_t id, double time);
double loom_glide_speed(uint64_t id, double time);
double loom_glide_arrival(uint64_t id, double offset);
double loom_glide_momentum_end(uint64_t id, double time);
bool loom_glide_bouncing(uint64_t id, double time);
LoomBridgeAnswer loom_glide_samples(uint64_t id, double start, double limit);
bool loom_glide_read(uint64_t id, double *_Nonnull times, double *_Nonnull offsets, size_t count);

typedef struct { double start, track, visible, content; } LoomScrollBar;
typedef struct { double amount; bool holds, moves; } LoomScrollPress;
bool loom_bar_needed(LoomScrollBar bar);
double loom_bar_length(LoomScrollBar bar, double offset);
double loom_bar_position(LoomScrollBar bar, double offset, double length);
double loom_bar_offset(LoomScrollBar bar, double point, double grab, double length);
double loom_bar_strength(double age, double hold, double fade);
LoomScrollPress loom_bar_press(double point, double knob, double length, bool jumps, double page);

typedef struct { double x, y, width, height; } LoomControlRect;
typedef struct { double origin, farFrom, nearFrom, trailFrom, trailUntil; bool far, mayNear, reset, bottom; } LoomJumpPlan;
LoomJumpPlan loom_scroll_jump(double old, double shown, double target, double height, double limit, bool replacing, double position, double duration, double now);
bool loom_scroll_settled(double offset, double target);
bool loom_scroll_ignore(bool animated, double overscroll, double offset, double target, double limit);
double loom_scroll_displacement(double from, double to, double scale);
double loom_scroll_clamped(double offset, double limit);
double loom_scroll_reveal(LoomControlRect row, LoomControlRect view, double current, double top, double bottom, double gap);
uint32_t loom_scroll_anchor(const uint8_t *_Nonnull name, size_t length);
double loom_scroll_target(LoomControlRect row, LoomControlRect view, LoomControlRect content, double top, double bottom, bool horizontal, bool rtl, bool pager, uint32_t anchor, double offset);
#endif
