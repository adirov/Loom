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
uint32_t loom_glass_composite(const double *_Nonnull input, size_t count, double *_Nonnull rows, size_t length);
LoomGlassFill loom_glass_blur_fill(double lighten, double darken, double normal);
double loom_glass_shadow_vibrancy(double opacity, double contribution);
double loom_glass_hdr_scale(double maximum, double headroom);

#endif
