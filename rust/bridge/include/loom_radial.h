#ifndef LOOM_RADIAL_H
#define LOOM_RADIAL_H

#include "loom_bridge.h"

#define LOOM_RADIAL_START 0u
#define LOOM_RADIAL_ADVANCE 1u
#define LOOM_RADIAL_SET 2u

#define LOOM_RADIAL_FORCE 1u
#define LOOM_RADIAL_ANIMATED 2u
#define LOOM_RADIAL_REDUCED 4u

#define LOOM_RADIAL_AS_IT_IS 0u
#define LOOM_RADIAL_LATER 1u
#define LOOM_RADIAL_TO_THE_END 2u
#define LOOM_RADIAL_VOICE 3u
#define LOOM_RADIAL_VOICE_OUTLINE 4u
#define LOOM_VOICE_INPUTS 14
#define LOOM_VOICE_WAVE 50
#define LOOM_VOICE_FRAME 104

typedef struct { double curve, from, to, start, delay, duration, a, b; } LoomRadialTrack;

typedef struct {
    double diameter, line_width, twist, clockwise, has_cancel_icon, finishes_ring_fade, scale;
    double glyph, progress, force;
    double ring_alpha, ring_progress, ring_target;
    double morph, swap_from, has_swap_morph, swap_morph, swap_scales, flow_value;
    double has_flow, flow_diameter, flow_radius, flow_stem, flow_entry, flow_angle;
    double rotates, rotation_begin, rotation_from, rotation_phase, has_rotation_start, rotation_start;
    double horizon;
    LoomRadialTrack progress_track, alpha_track, morph_track, swap_track, flow_track;
} LoomRadialModel;

typedef struct { double content, value, alpha, scale, old, old_value, old_alpha, old_scale, has_flow, flow; } LoomRadialBody;

typedef struct {
    double is_shown, time, rotates, rotation_begin, rotation_from, ring_alpha, ring_progress;
    LoomRadialBody drawn, body;
} LoomRadialFrame;

uint32_t loom_radial_change(uint32_t kind, double time, double glyph, double progress, uint32_t flags, void *_Nonnull model, size_t length);
uint32_t loom_radial_frames(uint32_t kind, double time, const void *_Nonnull model, size_t count, void *_Nonnull output, size_t length);
typedef struct { double from_x, from_y, to_x, to_y; } LoomRadialSegment;
typedef struct { LoomRadialSegment stem, first, second; double line_width; } LoomRadialShape;
typedef struct { double x, y, width, height; } LoomBlurRect;
typedef struct { LoomBlurRect gradient, solid; } LoomBlurFrames;
LoomRadialShape loom_radial_glyph(uint32_t kind, double diameter, double inner, double value);
uint32_t loom_radial_flow_path(double diameter, double x, double y, double radius, double *_Nonnull output, size_t length);
LoomBlurFrames loom_blur_frames(double width, double height, double shown, double edge, bool top);
uint32_t loom_blur_stops(double *_Nonnull output, size_t length);

#endif
