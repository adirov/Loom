#ifndef LOOM_SEGMENTS_H
#define LOOM_SEGMENTS_H
#include "loom_scroll.h"
#include "loom_vectors.h"

typedef struct { double width, height, customHeight, minimum, inset, selection; bool compact, custom, overlapping, rightToLeft, fillsHeight; } LoomSegmentsLook;

double loom_segments_height(LoomSegmentsLook look);
void loom_segments_widths(LoomSegmentsLook look, double *_Nullable widths, size_t count);
double loom_segments_maximum(LoomSegmentsLook look, const double *_Nullable labels, size_t count);
size_t loom_segments_slots(LoomSegmentsLook look, const double *_Nullable labels, size_t count, double offset, LoomControlRect *_Nullable slots, size_t length);
intptr_t loom_segments_hit(LoomSegmentsLook look, double x, const LoomControlRect *_Nullable slots, size_t count);
LoomControlRect loom_segments_label(LoomSegmentsLook look, LoomVectorPoint size, LoomControlRect slot, double scale);
LoomControlRect loom_segments_text(LoomSegmentsLook look, LoomVectorPoint size, LoomVectorPoint label, double scale);
LoomControlRect loom_segments_icon(LoomSegmentsLook look, intptr_t index, double textWidth, LoomVectorPoint label, double scale);
bool loom_segments_fit(double *_Nullable widths, size_t count, double space, double allowance);
LoomControlRect loom_segments_selection(double position, const LoomControlRect *_Nullable slots, size_t count);
double loom_segments_position(double x, const LoomControlRect *_Nullable slots, size_t count);

#endif
