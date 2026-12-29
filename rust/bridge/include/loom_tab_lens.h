#ifndef LOOM_TAB_LENS_H
#define LOOM_TAB_LENS_H
#include "loom_scroll.h"

typedef struct {
    double origin, period, window, offset;
    bool present, live;
} LoomTabClock;

typedef struct {
    double receipt, timer;
    bool replaying, has_timer;
} LoomTabStart;

typedef struct {
    double time;
    bool started, pending;
} LoomTabQueue;

typedef struct {
    LoomControlRect plain, shown, goal;
    double progress, optics;
    bool settled;
} LoomTabSample;

typedef struct {
    double progress, optics, height, opacity, magnification, drop, blur, shadow;
} LoomTabAppearance;

typedef struct { double response, damping; } LoomTabSpring;
typedef struct { intptr_t x, y, width, height; } LoomTabPixels;

intptr_t loom_tab_reordered_index(intptr_t index, intptr_t source, intptr_t destination, intptr_t count);

LoomBridgeAnswer loom_tab_motion_new(bool follows_tabs);
LoomBridgeAnswer loom_tab_motion_copy(uint64_t id);
void loom_tab_motion_follows(uint64_t id, bool tabs);
void loom_tab_motion_place(uint64_t id, LoomControlRect frame, double progress);
void loom_tab_motion_move(uint64_t id, LoomControlRect frame, double progress, double receipt);
void loom_tab_motion_remove(uint64_t id);
bool loom_tab_motion_until(uint64_t id, double time);
bool loom_tab_motion_settled(uint64_t id, double time);
LoomTabQueue loom_tab_motion_start(uint64_t id, LoomTabStart start, LoomTabClock clock, const double *_Nullable known, size_t count);
LoomTabSpring loom_tab_motion_spring(double delta, double from, double to);
double loom_tab_motion_hold(void);

#define LOOM_TAB_FRAME 0u
#define LOOM_TAB_PROGRESS 1u
#define LOOM_TAB_OPTICS 2u
#define LOOM_TAB_FLEX 3u
#define LOOM_TAB_STILL 4u
#define LOOM_TAB_SHEET 5u
#define LOOM_TAB_DESKTOP 6u

LoomTabSample loom_tab_motion_sample(uint64_t id, uint32_t mode, double time, LoomControlRect frame, LoomTabClock clock,
                                     const double *_Nullable known, size_t count, const double *_Nullable links, size_t length);
void loom_tab_motion_follow(uint64_t id, double center, double start, double width, double height, bool lifted, double time, double period);
void loom_tab_motion_centers(uint64_t id, double center, double start, double progress, double time, double period, bool has_period);
LoomControlRect loom_tab_motion_apply(uint64_t id, LoomControlRect frame, double time);
double loom_tab_motion_soft(double value, double lower, double upper);
bool loom_tab_flex_settled(uint64_t id, double time);

double loom_tab_lift(void);
LoomTabAppearance loom_tab_appearance(double height, double optics, double progress);
LoomTabPixels loom_tab_pixels(LoomControlRect frame, double scale);
size_t loom_tab_edges(LoomControlRect frame, double scale, LoomTabPixels bounds, LoomTabPixels *_Nonnull edges, size_t capacity);

#define LOOM_TAB_SAME 0u
#define LOOM_TAB_HIGHLIGHT 1u
#define LOOM_TAB_NEUTRAL 2u
#define LOOM_TAB_SELECTED 3u
#define LOOM_TAB_BLEND 4u

double loom_tab_ink_blur(void);
bool loom_tab_ink_matrix(uint32_t mode, bool dark, const double *_Nonnull color, size_t count,
                          const double *_Nonnull source, size_t length, double amount, double *_Nonnull output, size_t capacity);
#endif
