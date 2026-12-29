#ifndef LOOM_CLOCK_H
#define LOOM_CLOCK_H

#include "loom_bridge.h"

typedef struct {
    double duration, delay, a, b, c, d;
    uint32_t kind;
} LoomParsedCurve;

LoomBridgeAnswer loom_host_keyframes(const uint8_t *_Nonnull input, size_t count, bool copies, uint8_t *_Nonnull out, size_t capacity);
size_t loom_frame_grid(double start, double end, double step, size_t limit, double *_Nonnull out);
typedef struct { double omega, damping, fall, turn, lean, peak, scale; } LoomHostSpring;
LoomHostSpring loom_host_spring(double omega, double damping);
LoomHostSpring loom_host_settling_spring(double mass, double stiffness, double damping, double duration);
double loom_host_spring_duration(double mass, double stiffness, double damping);
double loom_host_spring_remaining(LoomHostSpring spring, double time);
double loom_host_spring_impulse(LoomHostSpring spring, double time);
double loom_host_spring_settle(LoomHostSpring spring, double distance, double tolerance, double rate, double limit);
LoomParsedCurve loom_curve_name(const char *_Nonnull name, size_t length, bool timing);
LoomParsedCurve loom_curve_value(const uint8_t *_Nonnull data, size_t length);
LoomParsedCurve loom_curve_bezier(double a, double b, double c, double d);
LoomParsedCurve loom_curve_continue(LoomParsedCurve curve, double distance, double remaining, double next);

/* All threads share one table of timelines: any thread may make, step and free one. Calls on the same timeline are made one at a time. */
uint64_t loom_clock_timeline_new(void);
bool loom_clock_timeline_free(uint64_t handle);
/* input and output are arrays of 64-bit words, count and length are in bytes */
uint32_t loom_clock_timeline_step(uint64_t handle, const uint64_t *_Nonnull input, size_t count, uint64_t *_Nonnull output, size_t length);

#endif
