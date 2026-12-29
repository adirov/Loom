#ifndef LOOM_GLASS_H
#define LOOM_GLASS_H

#include "loom_bridge.h"

typedef struct { uint64_t state; double value; } LoomWaveDraw;
typedef struct { double rest, maximum, crests, amplitude, travel, disc; } LoomWaveSettings;
typedef struct { double target, level, presence; bool active, settled; } LoomWaveState;

LoomWaveSettings loom_wave_settings(LoomWaveSettings settings);
double loom_wave_overflow(LoomWaveSettings settings);
double loom_wave_edge_inset(LoomWaveSettings settings, double width);
double loom_wave_disc_side(double disc);
double loom_wave_ease(double progress);
uint64_t loom_wave_random(int64_t seed, bool seeded);
LoomBridgeAnswer loom_wave_bar(size_t crests, int64_t seed, bool seeded);
LoomBridgeAnswer loom_wave_disc(int64_t seed, bool seeded);
LoomBridgeAnswer loom_wave_copy(uint64_t id);
LoomWaveDraw loom_wave_next(uint64_t state);
LoomWaveState loom_wave_state(uint64_t id);
bool loom_wave_set_level(uint64_t id, double level);
bool loom_wave_set_active(uint64_t id, bool active);
bool loom_wave_advance(uint64_t id, double seconds);
bool loom_wave_parameters(uint64_t id, double width, LoomWaveSettings settings, bool flat,
                          float *_Nonnull output, size_t count);

LoomBridgeAnswer loom_glass_program(const uint64_t *_Nonnull words, size_t count,
                                    const uint8_t *_Nonnull pixels, size_t length);

typedef struct { double start[2], out[2], into[2], end[2]; } LoomGlassWaveArc;
typedef struct { double width, center_x, center_y, rest, amplitude; bool disc; } LoomGlassWaveArea;
typedef struct { double low, high, opacity; } LoomGlassWaveInk;

LoomGlassWaveInk loom_glass_wave_crest(const float *_Nonnull values, size_t count, size_t index,
                                        LoomGlassWaveArea area, LoomGlassWaveArc *_Nonnull arcs, size_t length);

uint32_t loom_glass_bounds(const uint64_t *_Nonnull words, size_t count, double *_Nonnull box, size_t length);
uint32_t loom_glass_fit(const uint64_t *_Nonnull words, size_t count, double *_Nonnull output, size_t length);
LoomBridgeAnswer loom_glass_outline(const uint64_t *_Nonnull words, size_t count, double *_Nonnull output, size_t length);
LoomBridgeAnswer loom_glass_outline_mask(uint64_t outline, size_t width, size_t height);
LoomBridgeAnswer loom_glass_ring_mask(const uint64_t *_Nonnull words, size_t count, size_t width, size_t height);

#endif
