#ifndef LOOM_VECTORS_H
#define LOOM_VECTORS_H

#include "loom_bridge.h"

uint32_t loom_vector_effect(const uint8_t *_Nonnull source, size_t count, const double *_Nonnull numbers, size_t number_count, uint8_t *_Nonnull output, size_t length);
uint32_t loom_vector_scaling(const uint8_t *_Nonnull text, size_t length, uint8_t *_Nonnull scaling);

typedef struct { double x, y, width, height; } LoomVectorRect;
typedef struct { int64_t line, location; double x, advance, line_start; } LoomVectorPen;
typedef struct { int64_t line, location; LoomVectorRect frame; double origin[2]; } LoomVectorGlyph;
typedef struct { int64_t lines; double height, origin[2]; bool is_centered; } LoomVectorTextBox;
typedef struct { size_t glyph, copy; double center[2], anchor[2], distance; } LoomVectorLayout;
typedef struct { LoomVectorRect rect; double radius, offset, speed, inset; int64_t copies; } LoomVectorTextPath;
typedef struct { double distance; int64_t copy; } LoomVectorCluster;
typedef struct { double point[2], angle, time; } LoomVectorSample;
typedef struct { double carried, duration; uint32_t state; } LoomVectorPlan;

size_t loom_vector_layouts(LoomVectorTextBox box, const LoomVectorPen *_Nonnull pens, size_t pen_count, const LoomVectorGlyph *_Nonnull glyphs, size_t count, double tracking, LoomVectorLayout *_Nonnull output, size_t length);
LoomVectorPlan loom_vector_plan(LoomVectorTextPath path, const LoomVectorCluster *_Nonnull clusters, size_t count, bool animate, double carried, LoomVectorSample *_Nonnull output, size_t length);

typedef struct { double x, y; } LoomVectorPoint;
typedef struct { double m11, m12, m14, m21, m22, m24, m41, m42, m44; } LoomVectorPlanar;

uint32_t loom_vector_mask_frames(const LoomVectorRect *_Nonnull rects, size_t count, LoomVectorRect bounds, LoomVectorPoint anchor, const LoomVectorPlanar *_Nonnull matrices, size_t matrix_count, LoomVectorPoint origin, LoomVectorPoint *_Nonnull output, size_t length);
size_t loom_vector_mask_polygon(LoomVectorRect rect, LoomVectorRect bounds, LoomVectorPoint anchor, LoomVectorPlanar matrix, LoomVectorPoint *_Nonnull output, size_t length);
uint32_t loom_vector_pad_vertices(const LoomVectorPoint *_Nonnull points, size_t count, LoomVectorPoint origin, LoomVectorPoint *_Nonnull output, size_t length);

typedef struct { uint32_t index, start, length; uint8_t scaling; bool found; } LoomVectorTableEntry;

LoomBridgeAnswer loom_vector_table_open(const uint8_t *_Nonnull bytes, size_t length);
LoomBridgeAnswer loom_vector_table_names(uint64_t table, const uint8_t *_Nonnull bytes, size_t length);
LoomVectorTableEntry loom_vector_table_lookup(uint64_t table, const uint8_t *_Nonnull bytes, size_t length, const uint8_t *_Nonnull name, size_t name_length);
bool loom_vector_table_contains(uint64_t table, const uint8_t *_Nonnull bytes, size_t length, const uint8_t *_Nonnull name, size_t name_length);
bool loom_vector_table_is_valid_name(const uint8_t *_Nonnull name, size_t length);
LoomBridgeAnswer loom_vector_table_encode(const uint8_t *_Nonnull input, size_t length);

#endif
