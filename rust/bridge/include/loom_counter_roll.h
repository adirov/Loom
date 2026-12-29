#ifndef LOOM_COUNTER_ROLL_H
#define LOOM_COUNTER_ROLL_H

#include "loom_bridge.h"

typedef struct { size_t end; double x, y; uint8_t numeric, separator, animates; } LoomRollPart;
typedef struct { double width, origin, last; } LoomRollLine;
typedef struct { LoomBridgeAnswer state; size_t bytes; double end; } LoomRollState;
typedef struct { size_t end; double x, advance, offset, scale, opacity; } LoomRollGlyph;
typedef struct { size_t index, replaced; uint8_t kind; } LoomRollStep;
typedef struct { size_t removed; double direction; } LoomRollPlan;

double loom_counter_slide(double old, double next, double widest);
LoomRollState loom_counter_change(uint64_t id, const LoomRollPart *_Nonnull parts, size_t count, const uint8_t *_Nonnull text, size_t length, size_t split, LoomRollLine old, LoomRollLine next, bool reversed, double time);
size_t loom_counter_glyphs(uint64_t id, double time, LoomRollGlyph *_Nonnull glyphs, size_t count, uint8_t *_Nonnull text, size_t length);
LoomRollPlan loom_counter_plan(const LoomRollPart *_Nonnull parts, size_t count, const uint8_t *_Nonnull text, size_t length, size_t old, size_t leaving, bool animated, bool reversed, LoomRollStep *_Nonnull steps, size_t capacity);

#endif
