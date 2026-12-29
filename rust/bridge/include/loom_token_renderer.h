#ifndef LOOM_TOKEN_RENDERER_H
#define LOOM_TOKEN_RENDERER_H

#include "loom_scroll.h"

typedef struct { int64_t id; uint32_t part; } LoomChipPrior;
typedef struct { int64_t id; double width, height; } LoomChipMeasure;
typedef struct { uint32_t part; LoomControlRect frame, title, clear; } LoomChipSlot;
typedef struct { LoomControlRect input; double height; uint32_t last; bool added; } LoomChipStrip;
typedef struct { double overflow, origin, reveal; } LoomChipScroll;

LoomChipStrip loom_chip_strip(const LoomChipPrior *previous, size_t before, const LoomChipMeasure *labels, size_t count,
                             uint32_t last, double width, bool mirrored, LoomChipSlot *output, size_t capacity);
LoomChipScroll loom_chip_scroll(double height, double padding, double top, double visible, double offset, double y);
uint8_t loom_chip_key(const char *_Nonnull name, size_t length, bool mirrored, bool selected, bool empty, bool rtl);

#endif
