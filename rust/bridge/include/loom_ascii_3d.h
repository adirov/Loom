#ifndef LOOM_ASCII_3D_H
#define LOOM_ASCII_3D_H

#include "loom_bridge.h"

#define LOOM_ASCII_DRAW 0u
#define LOOM_ASCII_CELLS 1u
#define LOOM_ASCII_EDGES 2u
#define LOOM_ASCII_REFINE 3u
#define LOOM_ASCII_COMPOSE 4u
#define LOOM_ASCII_UNIFORMS 5u

typedef struct { float center, band, blur; } LoomTiltFocus;
typedef struct { intptr_t top, bottom; } LoomTiltRows;
LoomTiltFocus loom_tilt_focus(float center, float band, float blur);
float loom_tilt_ramp(LoomTiltFocus focus, float y);
LoomTiltRows loom_tilt_rows(LoomTiltFocus focus, intptr_t height);
float loom_tilt_level(float sigma);
intptr_t loom_tilt_count(float sigma, intptr_t width, intptr_t height);

typedef struct { float l, a, b; } LoomAsciiLab;
LoomAsciiLab loom_ascii_3d_lab(float r, float g, float b, bool linear);
bool loom_ascii_3d_normalize(float *_Nonnull values, size_t length);
LoomBridgeAnswer loom_ascii_3d_new(void);
size_t loom_ascii_3d_bytes(uint64_t id);
uint8_t loom_ascii_3d_display(float linear);
size_t loom_glyph_level_bytes(void);
uint32_t loom_glyph_levels(const uint8_t *_Nonnull alpha, size_t count,
                           uint8_t *_Nonnull output, size_t length);
uint32_t loom_ascii_3d_grid(const uint32_t *_Nonnull settings, size_t count, size_t budget,
                            uint32_t *_Nonnull output, size_t length);
uint32_t loom_ascii_3d_bounds(const void *_Nonnull input, size_t count, void *_Nonnull output, size_t length);
size_t loom_ascii_3d_fine(size_t cw, size_t ch, size_t cols, size_t rows, size_t w, size_t h,
                          const void *_Nonnull rects, size_t floats, void *_Nonnull output, size_t capacity);
uint32_t loom_ascii_3d_sample(const uint8_t *_Nonnull pixels, size_t size, size_t width, size_t height,
                              float u, float v, float *_Nonnull output, size_t length);
uint32_t loom_ascii_3d_render(uint64_t id, const uint32_t *_Nonnull settings, size_t count,
                              const float *_Nonnull depth, size_t depths,
                              const uint8_t *_Nonnull pixels, size_t size,
                              const void *_Nonnull info, size_t info_bytes,
                              const uint8_t *_Nonnull alpha, size_t alpha_bytes,
                              const uint8_t *_Nonnull small, size_t small_bytes,
                              const void *_Nonnull parents, size_t parent_bytes,
                              const void *_Nonnull children, size_t child_bytes,
                              void *_Nonnull output, size_t length);

#endif
