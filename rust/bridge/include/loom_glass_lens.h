#ifndef LOOM_GLASS_LENS_H
#define LOOM_GLASS_LENS_H

#include "loom_bridge.h"

typedef struct {
    double time;
    bool advanced;
} LoomLensInputTime;

typedef struct {
    double x, y, width, height, advance, text_width;
} LoomLensPill;

typedef struct {
    double width, height;
    intptr_t selected;
    uint8_t size;
    bool has_selection;
} LoomLensLayout;

typedef struct {
    double origin, period, callback_window, start_offset;
    bool live;
} LoomLensGrid;

typedef struct {
    double press, release_in_flight, release_settled, release_settled_other, release_after_drag, drag, animated_selection;
    int64_t animated_selection_frames;
    double selection_jump;
    int64_t press_frames, release_in_flight_frames, release_idle_frames, release_running_frames, release_after_drag_frames, release_stall_frames;
    double press_settle_epsilon, press_animation_end_lift, press_animation_end_move, press_animation_end_wide_move, wide_width_change;
} LoomLensLatency;

typedef struct {
    double quantum, settle, size_settle, lift_settle;
    int64_t hover_frames;
    bool has_size_settle, counts_delivered, stays_after_drop, stretch;
} LoomLensOptions;

typedef struct {
    intptr_t selected, released;
    double press_time;
    bool pressing;
} LoomLensStatus;

typedef struct {
    double x, y, width, height, p, stretch_x, stretch_y;
    double scale, glow_x, glow_y, glow_size, glow_base, glow_limit, opacity, big_opacity;
    intptr_t selected, layers;
    bool lifted, animating, grouped, active, white;
} LoomLensState;

LoomBridgeAnswer loom_glass_lens_new(LoomLensLayout layout, const LoomLensPill *_Nullable pills, size_t count);
void loom_glass_lens_layout(uint64_t id, LoomLensLayout layout, const LoomLensPill *_Nullable pills, size_t count);
void loom_glass_lens_grid(uint64_t id, LoomLensGrid grid, const double *_Nullable known, size_t count,
                          const double *_Nullable links, size_t length);
void loom_glass_lens_clear_grid(uint64_t id);
void loom_glass_lens_configure(uint64_t id, LoomLensOptions options);
void loom_glass_lens_latency(uint64_t id, LoomLensLatency latency);
LoomLensStatus loom_glass_lens_status(uint64_t id);
intptr_t loom_glass_lens_advance(uint64_t id, double time, bool resume);
double loom_glass_lens_release_time(uint64_t id);
bool loom_glass_lens_move(uint64_t id, double x, LoomLensInputTime input);
bool loom_glass_lens_exit(uint64_t id, LoomLensInputTime input);
void loom_glass_lens_down(uint64_t id, double x, double y, LoomLensInputTime input);
void loom_glass_lens_drag(uint64_t id, double x, double y, LoomLensInputTime input);
void loom_glass_lens_up(uint64_t id, double x, double y, LoomLensInputTime input);
void loom_glass_lens_cancel(uint64_t id, LoomLensInputTime input);
void loom_glass_lens_select(uint64_t id, intptr_t index, bool animated, LoomLensInputTime input, int64_t frames, bool has_frames);
LoomLensState loom_glass_lens_state(uint64_t id, LoomLensInputTime input);

#endif
