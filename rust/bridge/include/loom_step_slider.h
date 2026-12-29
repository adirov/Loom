#ifndef LOOM_STEP_SLIDER_H
#define LOOM_STEP_SLIDER_H
#include "loom_scroll.h"
#include "loom_vectors.h"

typedef struct { double width, height; intptr_t count; double minX, lineWidth, per, leading, trailing, top, shift, start, end; } LoomStepTrack;
typedef struct { double leading, trailing, top, bottom; } LoomStepEdges;
typedef struct { LoomControlRect title, image; } LoomStepTitle;

LoomStepTrack loom_step_track(LoomVectorPoint size, intptr_t count, LoomStepEdges edges, bool titled, const double *_Nullable markers, size_t length, double scale);
bool loom_step_same(LoomStepTrack a, LoomStepTrack b);
intptr_t loom_step_index(double value, intptr_t count);
bool loom_step_passed(intptr_t index, double position);
intptr_t loom_step_marks(LoomStepTrack track);
intptr_t loom_step_stride(LoomStepTrack track);
double loom_step_center(LoomStepTrack track, intptr_t index);
double loom_step_center_at(LoomStepTrack track, double position);
double loom_step_remainder(LoomStepTrack track, double position);
double loom_step_position(LoomStepTrack track, double x);
LoomControlRect loom_step_line(LoomStepTrack track);
LoomControlRect loom_step_square(LoomStepTrack track, intptr_t index);
LoomControlRect loom_step_dot(LoomStepTrack track, intptr_t index);
LoomControlRect loom_step_marker(LoomStepTrack track, intptr_t index, LoomVectorPoint size);
LoomControlRect loom_step_caption(LoomStepTrack track, LoomVectorPoint size);
LoomVectorPoint loom_step_title_room(LoomControlRect previous, LoomControlRect title, LoomControlRect image, bool hasImage);
LoomStepTitle loom_step_title(LoomStepTrack track, intptr_t index, LoomVectorPoint title, LoomVectorPoint image, bool hasImage, LoomVectorPoint room, bool hasRoom);
LoomControlRect loom_step_thumb(LoomStepTrack track, double position);
LoomControlRect loom_step_lifted(LoomControlRect rest);
LoomControlRect loom_step_press_area(LoomStepTrack track);
LoomControlRect loom_step_rect(LoomStepTrack track, intptr_t index);

typedef struct { intptr_t current, hostCurrent, count, committed, reported; double from, to, begin, position, until; bool settles, pressed, lifted, commits, reports, shown; } LoomStepState;
typedef struct { LoomStepState state; bool accepted, changes; double from; intptr_t index; } LoomStepChange;
typedef struct { LoomControlRect start, frame; bool lifted; } LoomStepPose;

double loom_step_target(LoomStepState state);
double loom_step_place(LoomStepState state, double time);
bool loom_step_settles(LoomStepState state, double time);
double loom_step_settled(double from, double to, double begin, double time);
int8_t loom_step_lens(LoomStepState state, bool installed, bool reduceMotion, bool enabled);
LoomStepPose loom_step_pose(LoomStepState state, LoomStepTrack track, LoomControlRect previous, bool hasPrevious);
LoomStepChange loom_step_show(LoomStepState state, double value, intptr_t count, bool changed, double time);
LoomStepChange loom_step_press(LoomStepState state, LoomStepTrack track, LoomVectorPoint point, bool lifts, bool reduceMotion, double time);
LoomStepChange loom_step_drag(LoomStepState state, LoomStepTrack track, double x);
LoomStepChange loom_step_release(LoomStepState state, bool reduceMotion, double time);
LoomStepChange loom_step_cancel(LoomStepState state);
LoomStepChange loom_step_drop(LoomStepState state);
LoomStepChange loom_step_report(LoomStepState state, intptr_t index);
LoomStepChange loom_step_nudge(LoomStepState state, intptr_t delta);
#endif
