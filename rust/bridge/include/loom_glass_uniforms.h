#ifndef LOOM_GLASS_UNIFORMS_H
#define LOOM_GLASS_UNIFORMS_H

#include "loom_bridge.h"

#define LOOM_GLASS_PANEL 0u
#define LOOM_GLASS_TINT 1u
#define LOOM_GLASS_FOREGROUND 2u
#define LOOM_GLASS_RIM 3u
#define LOOM_GLASS_VIBRANT 4u
#define LOOM_GLASS_SDF 5u
#define LOOM_GLASS_FLAGS 6u

typedef struct { double lighten, darken, normal; } LoomGlassFill;

uint32_t loom_glass_uniforms(uint32_t kind, const uint64_t *_Nonnull words, size_t count,
                             float *_Nonnull values, size_t length);
typedef struct { intptr_t x, y; } LoomGlassPixels;
typedef struct { double x, y, width, height; } LoomGlassFrame;
typedef struct { double x, y; } LoomGlassPair;
typedef struct { LoomGlassPair origin; intptr_t width, height; double texels; } LoomGlassCapture;
typedef struct {
    LoomGlassFrame frame, shape;
    LoomGlassPair canvas;
    double scale, backdrop, margin, apron, reach, outset;
    intptr_t noBase;
    bool yUp, stretch;
} LoomGlassPyramidRequest;
typedef struct {
    double c, cpx;
    bool downsampleCapture, yUp;
    intptr_t windowTexels[2], capOrigin[2], capSize[2], l0Origin[2], dst0[2];
    bool noBaseMip;
    intptr_t mips, nTop;
    double radiusL0, apron;
    intptr_t grid;
    bool captureHalf;
    double extent[2];
} LoomGlassPyramid;
LoomGlassFrame loom_glass_union(const double *_Nullable frames, size_t count);
LoomGlassCapture loom_glass_capture(LoomGlassFrame frame, double margin, double scale, const char *_Nonnull snap, size_t length);
LoomGlassPyramid loom_glass_pyramid(LoomGlassPyramidRequest request, const char *_Nonnull format, size_t length, const double *_Nonnull numbers, size_t count, uint64_t low, uint64_t high);
double loom_glass_max_blur(const double *_Nonnull numbers, size_t count, uint64_t low, uint64_t high);
bool loom_glass_pyramid_equal(LoomGlassPyramid a, LoomGlassPyramid b);
bool loom_glass_lossy(intptr_t w, intptr_t h);
LoomGlassCapture loom_glass_geometry(LoomGlassPyramid plan);
bool loom_glass_skips_pyramid(LoomGlassPyramid plan);
LoomGlassPixels loom_glass_pyramid_bounds(LoomGlassPyramid plan);
bool loom_glass_capture_lossy_by_rule(LoomGlassPyramid plan);
bool loom_glass_pyramid_lossy_by_rule(LoomGlassPyramid plan);
LoomGlassPixels loom_glass_tex_coord_base(LoomGlassPyramid plan);
LoomGlassPixels loom_glass_cap_origin_canvas(LoomGlassPyramid plan);
LoomGlassPixels loom_glass_l0_origin_canvas(LoomGlassPyramid plan);
LoomGlassPixels loom_glass_stored_size(LoomGlassPyramid plan);
LoomBridgeAnswer loom_glass_model(const uint64_t *_Nonnull words, size_t count, const uint8_t *_Nonnull pixels, size_t length);
uint32_t loom_glass_recipe(const double *_Nonnull input, size_t count, double *_Nonnull values, size_t length);
double loom_glass_edge_highlight(double scale);
uint32_t loom_glass_composite(const double *_Nonnull input, size_t count, double *_Nonnull rows, size_t length);
LoomGlassFill loom_glass_blur_fill(double lighten, double darken, double normal);
double loom_glass_shadow_vibrancy(double opacity, double contribution);
float loom_glass_half(float x);
size_t loom_glass_variant(bool c, bool r, bool e, uint8_t *_Nonnull out, size_t length);
LoomBridgeAnswer loom_glass_layout(void);
double loom_glass_hdr_scale(double maximum, double headroom);

#endif
