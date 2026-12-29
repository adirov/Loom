#ifndef LOOM_GLASS_FIELDS_H
#define LOOM_GLASS_FIELDS_H

#include "loom_bridge.h"

typedef struct { double x, y, width, height; } LoomGlassFieldRect;
typedef struct { double x, margin; } LoomGlassFieldMargin;
typedef struct { size_t width, height; } LoomGlassFieldSize;
typedef struct { float sigma, stride; } LoomGlassFieldBlur;
typedef struct { LoomGlassFieldRect rect; double clamp; } LoomGlassFieldLayout;
typedef struct { LoomGlassFieldRect rect; double width, height; } LoomGlassFieldMember;
typedef struct { size_t width, height, from, into; float parameters[4]; } LoomGlassFieldPart;
typedef struct { size_t width, height; double depth; } LoomGlassFieldUnion;
typedef struct {
    int64_t jump;
    float parameters[3];
    uint8_t kind, source, target;
} LoomGlassFieldStage;

typedef struct { bool enabled, recycle, hostChanged; } LoomGlassGroupUpdate;
LoomGlassGroupUpdate loom_glass_group_update(double existing, bool present, double spacing, bool factory, bool host);

typedef struct { bool candidate, ascend; } LoomGlassGroupAncestor;
typedef struct { bool covered, checkPaint, enter, checkClip; } LoomGlassGroupNeighbor;
LoomGlassGroupAncestor loom_glass_group_ancestor(size_t depth, double spacing, bool interactive);
LoomGlassGroupNeighbor loom_glass_group_neighbor(LoomGlassFieldRect own, LoomGlassFieldRect target, bool loom, bool member);

LoomGlassFieldMargin loom_glass_margin_entry(bool dark, size_t index);
double loom_glass_margin(double side, bool dark);
double loom_glass_group_clamp(double side, double spacing, bool dark);
LoomGlassFieldRect loom_glass_image_rect(LoomGlassFieldRect box, bool dark);
LoomGlassFieldRect loom_glass_group_image_rect(LoomGlassFieldRect box, double side, double spacing, bool dark);
LoomGlassFieldSize loom_glass_field_size(double width, double height, double scale);
bool loom_glass_affordable(int64_t width, int64_t height, int64_t segments);
uint16_t loom_glass_half_bits(float value);
uint32_t loom_glass_halves(const float *_Nonnull values, size_t count, uint8_t *_Nonnull bytes, size_t length);
size_t loom_glass_jumps(int64_t width, int64_t height, int64_t *_Nonnull jumps, size_t length);
intptr_t loom_glass_crossings(const float *_Nonnull segments, size_t count, size_t limit);
bool loom_glass_fillable(const uint64_t *_Nonnull words, size_t count, double scale);
bool loom_glass_field_exact(const uint64_t *_Nonnull words, size_t count, int64_t width, int64_t height);
bool loom_glass_field_buildable(const uint64_t *_Nonnull words, size_t count, int64_t width, int64_t height, double scale);
LoomBridgeAnswer loom_glass_segments(const uint64_t *_Nonnull words, size_t count, double tolerance, size_t limit);
bool loom_glass_segments_read(uint64_t id, float *_Nonnull values, size_t length);
LoomBridgeAnswer loom_glass_field_schedule(const uint64_t *_Nonnull words, size_t count, int64_t width, int64_t height,
                                          LoomGlassFieldStage *_Nonnull stages, size_t length);
LoomGlassFieldBlur loom_glass_field_blur(double blur, double scale);
LoomGlassFieldLayout loom_glass_field_layout(const LoomGlassFieldRect *_Nonnull boxes, size_t count,
                                            double spacing, bool dark, LoomGlassFieldRect *_Nonnull rects, size_t length);
LoomGlassFieldUnion loom_glass_field_union(const LoomGlassFieldMember *_Nonnull members, size_t count, LoomGlassFieldRect rect,
                                          double smoothness, double clamp, double scale, LoomGlassFieldPart *_Nonnull parts, size_t length);

#endif
