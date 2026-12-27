#ifndef LOOM_NAVIGATION_H
#define LOOM_NAVIGATION_H
#include "loom_scroll.h"

typedef struct { double width, exitX, leading, trailing, depth; } LoomStageInput;
typedef struct { double keep, inset; bool full; } LoomRouteInput;
typedef struct { double start, end, origin, target; } LoomRoutePositions;
typedef struct { double active, previous; float opacity; } LoomSwipePositions;
typedef struct { double distance, velocity, time; bool back, moved; } LoomSwipeSample;
double loom_route_kept(double keep, double width);
double loom_route_width(LoomStageInput stage);
double loom_route_duration(LoomStageInput stage, double base);
double loom_route_x(double x, double width, double container, bool rtl);
double loom_route_retreat(double width, double depth, bool full, double shift);
LoomRoutePositions loom_route_transition(LoomStageInput stage, bool push, LoomRouteInput incoming, LoomRouteInput outgoing, double from, double interactive, double shift);
LoomSwipePositions loom_route_swipe(double width, double depth, double delta, double active, double previous, bool full);
bool loom_swipe_begins(double x, double y);
double loom_swipe_delta(double x, bool inverted, bool rtl);
LoomSwipeSample loom_swipe_track(LoomSwipeSample state, double delta, double now);
bool loom_swipe_commit(LoomSwipeSample state, double width, double now, bool cancelled, bool flings);
double loom_reveal_center(double viewport, double top, double bottom, double content, double scale, double row, double height);
typedef struct { double top, bottom, x, y; bool horizontal, hold, grid; } LoomDragInput;
typedef struct { LoomControlRect resting; double cx, cy, rowX, rowY, bubbleX, bubbleY; bool rowMirrored, bubbleMirrored; } LoomFlightViewport;
bool loom_flight_frames(LoomFlightViewport viewport, const int64_t *_Nonnull lengths, size_t channels, const double *_Nonnull data, size_t count, LoomControlRect *_Nonnull output, size_t capacity);
LoomControlRect loom_flight_contents(LoomControlRect layer, LoomControlRect attached, bool flipped);
double loom_flight_landing(double since, double delay, double duration, double limit);
bool loom_flight_prune(intptr_t count);
bool loom_reorder_spring(LoomDragInput drag, bool followed);
intptr_t loom_reorder_offset(intptr_t index, intptr_t delta, intptr_t low, intptr_t high);
bool loom_reorder_lift(LoomDragInput drag, double x, double y);
bool loom_reorder_hold(LoomDragInput drag, double x, double y);
LoomControlRect loom_reorder_position(LoomDragInput drag, double x, double y, double ox, double oy, double cx, double cy, double start);
double loom_reorder_scroll(LoomDragInput drag, double x, double y, LoomControlRect frame);
#endif
