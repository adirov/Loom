#ifndef LOOM_TERRAIN_PARTICLES_H
#define LOOM_TERRAIN_PARTICLES_H

#include "loom_bridge.h"

typedef struct {
    uint32_t seed;
    float amplitude, scale;
    uint32_t octaves;
} LoomTerrainNoise;

typedef struct {
    uint32_t width, depth;
    float cell, step;
    uint32_t blocks, has_steep, steep;
} LoomTerrainGrid;

typedef struct { float height; uint32_t color; } LoomTerrainStop;

typedef struct {
    float lo[3], hi[3];
    uint32_t triangles, offset, length, packed;
} LoomTerrainEntry;

typedef struct { uint32_t chunk, offset; } LoomTerrainSource;

typedef struct {
    float center[2], radius, amount, scale_y, local_min[2], local_max[2], world_x[4], world_z[4];
} LoomTerrainBrush;

typedef struct { uint32_t index; float height; } LoomTerrainHeightEdit;

typedef struct { uint32_t status; size_t edits, dirty; } LoomTerrainSculptResult;

typedef struct { LoomBridgeAnswer data; bool edited; } LoomTerrainEditedPage;

float loom_terrain_height(LoomTerrainNoise noise, float x, float z);
uint32_t loom_terrain_color(LoomTerrainGrid grid, const LoomTerrainStop *_Nonnull stops, size_t stop_count,
                            const float *_Nonnull heights, size_t count, float height, float up);
uint32_t loom_terrain_make_heights(LoomTerrainNoise noise, uint32_t width, uint32_t depth, float cell,
                                   float *_Nonnull output, size_t length);
LoomTerrainSculptResult loom_terrain_sculpt(LoomTerrainGrid grid, LoomTerrainBrush brush,
                                            const float *_Nonnull samples, size_t sample_count,
                                            LoomTerrainHeightEdit *_Nonnull edits, size_t edit_count,
                                            uint32_t *_Nonnull dirty, size_t dirty_count);
uint32_t loom_terrain_smooth_page(LoomTerrainGrid grid, const LoomTerrainStop *_Nonnull stops, size_t stop_count,
                                  const uint32_t *_Nonnull indices, size_t count,
                                  const float *_Nonnull samples, size_t sample_count,
                                  uint32_t *_Nonnull words, size_t word_count, LoomTerrainEntry *_Nonnull entries);
LoomTerrainEditedPage loom_terrain_edited_page(LoomTerrainGrid grid, const LoomTerrainStop *_Nonnull stops, size_t stop_count,
                                               const LoomTerrainSource *_Nonnull sources, size_t count,
                                               const float *_Nonnull samples, size_t sample_count,
                                               const float *_Nonnull original, size_t original_count,
                                               LoomTerrainEntry *_Nonnull entries);
LoomBridgeAnswer loom_terrain_mesh_entries(LoomTerrainGrid grid, const LoomTerrainStop *_Nonnull stops, size_t stop_count,
                                           const uint32_t *_Nonnull indices, size_t count,
                                           const float *_Nonnull samples, size_t sample_count,
                                           bool packed, LoomTerrainEntry *_Nonnull entries);
uint32_t loom_terrain_triangle_indices(uint32_t *_Nonnull output, size_t count);
uint32_t loom_terrain_strip_indices(uint16_t *_Nonnull output, size_t count);
uint32_t loom_terrain_quad_indices(uint16_t *_Nonnull output, size_t count);

LoomBridgeAnswer loom_3d_box(void);
LoomBridgeAnswer loom_3d_card(void);
LoomBridgeAnswer loom_3d_card_grid(intptr_t cells);
LoomBridgeAnswer loom_3d_plane(void);
LoomBridgeAnswer loom_3d_sphere(intptr_t segments, intptr_t rings);
LoomBridgeAnswer loom_3d_cylinder(intptr_t segments);

typedef struct { LoomBridgeAnswer data; float scale; } LoomVoxelModelAnswer;

LoomVoxelModelAnswer loom_3d_voxels(uint32_t sx, uint32_t sy, uint32_t sz, float scale,
                                   const uint32_t *_Nonnull palette, size_t palette_count,
                                   const uint8_t *_Nonnull grid, size_t grid_count);

LoomBridgeAnswer loom_particle_cards(double time, const float *_Nonnull view, size_t view_count,
                                    const float *_Nonnull systems, size_t system_values,
                                    const uint32_t *_Nonnull codes, size_t code_values,
                                    const float *_Nonnull samples, size_t sample_count);
uint32_t loom_particle_rebuild_grid(float x, float z, float cell, const float *_Nonnull obstacles,
                                   size_t obstacle_count, const float *_Nonnull samples,
                                   size_t sample_count, float *_Nonnull output, size_t length);

typedef struct { double x, y, width, height; } LoomParticleArea;
typedef struct { double x, y; } LoomParticlePoint;
typedef struct { double birth_rate, lifetime, lifetime_range; } LoomParticleCellRates;
typedef struct { double birth_rate, span; } LoomParticleRate;
typedef struct { float birth_rate, span; } LoomParticleRateF32;
typedef struct { double time, red, green, blue, alpha; } LoomParticleKeyframe;
typedef struct { bool found, has_speed; LoomParticleKeyframe start, speed; } LoomParticleFade;

uint64_t loom_particle_seed(const uint8_t *_Nonnull bytes, size_t count);
LoomParticleArea loom_particle_area(double width, double height, double x, double y, double w, double h);
LoomParticlePoint loom_particle_circle(double x, double y, double width, double angle, double fraction);
double loom_particle_radians(double degrees);
double loom_particle_duration(double value);
double loom_particle_burst_duration(double value, double maximum);
uint32_t loom_particle_clamp_cells(const LoomParticleCellRates *_Nonnull input, size_t count, double max_duration,
                                   bool has_max_life, double max_life, LoomParticleCellRates *_Nonnull output);
double loom_particle_cell_rate_scale(const LoomParticleRate *_Nonnull input, size_t count, double limit);
float loom_particle_cell_rate_scale_f32(const LoomParticleRateF32 *_Nonnull input, size_t count, float limit);
uint32_t loom_particle_even_times(double *_Nonnull output, size_t count);
uint32_t loom_particle_normalized_times(const double *_Nonnull input, size_t count, double *_Nonnull output);
uint32_t loom_particle_keyframes(const LoomParticleKeyframe *_Nonnull input, size_t count, bool has_times,
                                 LoomParticleKeyframe *_Nonnull output);
LoomParticleFade loom_particle_fade(const LoomParticleKeyframe *_Nonnull input, size_t count, double lifetime);

typedef struct {
    float x;
    float y;
    float z;
} LoomRigVector;

typedef struct {
    float x;
    float y;
    float z;
    float w;
} LoomRigQuaternion;

LoomRigQuaternion loom_terrain_contact(LoomTerrainGrid grid, const float *_Nonnull heights, size_t count,
                                       LoomRigVector origin, LoomRigVector direction, bool ray);

typedef struct {
    LoomRigQuaternion columns[4];
} LoomRigMatrix;

typedef struct { float x, z, cell; } LoomParticleSquare;

LoomParticleSquare loom_particle_square(float x, float z, float cell);
float loom_particle_cell(LoomParticleSquare grid, float x, float z, float extent, double time, LoomRigVector last, double previous);
float loom_particle_elevation(LoomParticleSquare grid, const float *samples, size_t count, float x, float z);
uint32_t loom_particle_project(LoomParticleSquare square, LoomTerrainGrid grid, const float *heights, size_t count, LoomRigMatrix world,
                               const float *obstacles, size_t obstacleCount, float *output, size_t length);


typedef struct {
    LoomBridgeAnswer codes, additions;
    size_t dropped;
} LoomGlyphList;

typedef struct {
    LoomGlyphList glyphs;
    LoomBridgeAnswer splashes;
    size_t count, splashCount;
    LoomRigVector at, area, velocityLow, velocityHigh, gravity;
    float wind, drag, wander, life[2], cycle[2], size[2], stretch, spin[2], bounce, splashSize, splashLife, rings, farFade;
    LoomRigVector colorStart, colorEnd;
    uint32_t seed;
    bool followCamera, collide, lit;
} LoomParticleSettings;

LoomGlyphList loom_glyph_codes(const uint8_t *text, size_t length, const uint32_t *assigned, size_t count, bool extended, size_t limit);
LoomParticleSettings loom_particle_settings(const uint8_t *request, size_t length, const uint32_t *assigned, size_t count, bool extended);
size_t loom_particle_budget(uint8_t trust);
typedef struct { uint32_t words[4]; } LoomPackedGlyphs;
LoomPackedGlyphs loom_particle_codes(const uint8_t *input, size_t length);
LoomBridgeAnswer loom_particle_letters(LoomPackedGlyphs glyphs, size_t count);


typedef struct {
    size_t count;
    uint32_t active;
} LoomEmitterState;

typedef struct {
    LoomBridgeAnswer image;
    LoomEmitterState state;
    LoomRigVector facing;
    uint32_t fixed_facing, additive;
} LoomEmitterInfo;

typedef struct {
    LoomRigQuaternion place, motion, color, extra;
} LoomEmitterInstance;

typedef struct { size_t count, capacity; uint64_t seed; } LoomConfettiBatch;
typedef struct { float x, y, power; uint32_t burst; } LoomConfettiEmission;
typedef struct { float px, py, vx, vy, draws[8]; } LoomConfettiSeed;
typedef struct {
    float px, py, vx, vy, angle, spin, phase, flipSpeed, life, maxLife, halfW, halfH;
    uint32_t rgb, shape;
} LoomConfettiParticle;
typedef struct {
    float px, py, axx, axy, ayx, ayy;
    uint32_t color, shape;
} LoomConfettiInstance;
typedef struct {
    float px, py, axx, axy, ayx, ayy;
    uint32_t rgb;
    float alpha;
    uint32_t shape;
} LoomConfettiSample;

LoomBridgeAnswer loom_confetti_open(void);
size_t loom_confetti_limit(uint8_t trust);
size_t loom_confetti_count(double value, bool burst);
float loom_confetti_power(double value);
float loom_confetti_point(double value);
LoomRigQuaternion loom_confetti_start(LoomConfettiEmission emission, LoomRigQuaternion draws);
LoomConfettiBatch loom_confetti_emit(uint64_t id, size_t count, size_t limit, const uint32_t *_Nonnull colors,
                                    size_t color_count, LoomConfettiEmission emission, uint64_t seed);
LoomConfettiBatch loom_confetti_spawn(uint64_t id, size_t limit, const uint32_t *_Nonnull colors, size_t color_count,
                                     const LoomConfettiSeed *_Nonnull seeds, size_t count);
LoomConfettiBatch loom_confetti_step(uint64_t id, float dt, float x, float y, float floor);
LoomConfettiBatch loom_confetti_clear(uint64_t id);
LoomConfettiParticle loom_confetti_particle(uint64_t id, size_t index);
uint32_t loom_confetti_instances(uint64_t id, LoomConfettiInstance *_Nonnull output, size_t count);
uint32_t loom_confetti_samples(uint64_t id, LoomConfettiSample *_Nonnull output, size_t count);

typedef struct {
    float x, y, z, height;
    uint32_t color, glyph;
} LoomGrassCard;

typedef struct {
    LoomBridgeAnswer blades;
    LoomRigVector lo, hi;
    float sway, radius;
    uint32_t weight;
} LoomGrassField;

typedef struct {
    size_t count;
    double end;
} LoomDustState;

size_t loom_grass_budget(uint8_t trust);
LoomGrassField loom_grass_field(const uint8_t *input, size_t length, const uint8_t *glyphs, size_t count, size_t budget);
uint32_t loom_grass_blades(uint64_t id, LoomGrassCard *output, size_t count);
LoomBridgeAnswer loom_dust_open(void);
LoomDustState loom_dust_spawn(uint64_t id, LoomRigVector point, uint32_t color, double time);
size_t loom_dust_cards(uint64_t id, double time, LoomGrassCard *output, size_t count);

LoomBridgeAnswer loom_emitter_open(void);
LoomEmitterInfo loom_emitter_update(uint64_t id, const uint8_t *_Nonnull input, size_t length);
size_t loom_emitter_budget(uint8_t trust);
LoomEmitterState loom_emitter_advance(uint64_t id, float seconds, LoomRigMatrix world, size_t budget);
uint32_t loom_emitter_instances(uint64_t id, LoomEmitterInstance *_Nonnull output, size_t count);
LoomRigQuaternion loom_emitter_sample(uint64_t id, size_t index, uint32_t velocity);

typedef struct {
    LoomRigVector translation;
    LoomRigQuaternion rotation;
    LoomRigVector scale;
} LoomRigPose;

typedef struct {
    int32_t parent;
    LoomRigPose pose;
} LoomRigJoint;

typedef struct {
    float stiffness;
    float damping;
    LoomRigVector gravity;
    LoomRigVector wind;
    uint32_t scene_wind;
} LoomRigSpring;

typedef struct {
    uint32_t joint_count;
    LoomRigSpring spring;
} LoomRigSpringInput;

typedef struct {
    int32_t pelvis;
    int32_t root;
    int32_t lean_joint;
    uint32_t foot_count;
    uint32_t look_count;
    uint32_t eye_count;
} LoomRigBinding;

typedef struct {
    uint32_t joint;
    LoomRigVector axis;
    float length;
} LoomRigSpringLink;

typedef struct {
    uint32_t source;
    uint32_t end;
    uint32_t link_count;
    LoomRigSpringLink links[11];
} LoomRigSpringBinding;

typedef struct {
    float value;
    uint8_t present;
} LoomRigOptionalFloat;

typedef struct {
    LoomRigVector position;
    LoomRigMatrix instance;
    float dt;
    float walk_speed;
    float run_speed;
    float lean;
    float turn;
    LoomRigOptionalFloat playback_speed;
    LoomRigOptionalFloat walk_duration;
    LoomRigOptionalFloat run_duration;
    uint8_t enabled;
    uint8_t face;
    uint8_t managed;
    uint8_t idle_available;
} LoomRigLocomotion;

typedef struct {
    float speed;
    float run_weight;
    uint8_t changed;
    uint8_t walk;
    uint8_t idle;
} LoomRigPlayback;

typedef struct {
    uint32_t state;
    LoomRigPlayback playback;
    LoomRigVector velocity;
    float speed;
    float heading;
    float yaw_offset;
    float lean_roll;
    float lean_pitch;
    uint8_t moving;
} LoomRigMotion;

typedef struct {
    float weight;
    float max_step;
    float tilt;
    uint8_t enabled;
    uint8_t align;
    uint8_t track_contact;
} LoomRigFootIK;

typedef struct {
    float weight;
    float smoothing;
    float yaw_limit;
    float pitch_limit;
    uint8_t enabled;
} LoomRigLook;

typedef struct {
    LoomRigMatrix instance;
    float dt;
    float time;
    LoomRigVector scene_wind;
    LoomRigVector look_target;
    LoomRigFootIK foot_ik;
    LoomRigLook look;
    uint8_t has_look_target;
} LoomRigFrame;

typedef struct {
    float x;
    float z;
    float top;
    float bottom;
} LoomRigQuery;

typedef struct {
    uint32_t state;
    uint32_t count;
    LoomRigQuery queries[4];
} LoomRigQueries;

typedef struct {
    float height;
    LoomRigVector normal;
    uint32_t present;
} LoomRigHit;

typedef struct {
    float offset;
    LoomRigVector normal;
    float ankle;
    LoomRigVector landed;
    uint8_t contact;
    uint8_t settled;
    uint8_t has_landed;
} LoomRigLeg;

typedef struct {
    LoomRigVector tail;
    LoomRigVector previous;
} LoomRigLinkState;

typedef struct {
    LoomRigVector root;
    uint32_t link_count;
    LoomRigLinkState links[11];
} LoomRigChain;

typedef struct {
    uint32_t state;
    float pelvis_offset;
    float look_yaw;
    float look_pitch;
    float look_weight;
    float spring_clock;
    uint8_t active;
    LoomRigLeg legs[4];
} LoomRigResult;

LoomBridgeAnswer loom_rig_make(LoomRigBinding binding, const LoomRigJoint *_Nonnull joints, size_t joint_count,
                              const uint32_t *_Nonnull indices, size_t index_count,
                              const LoomRigSpringInput *_Nonnull springs, size_t spring_count);
uint32_t loom_rig_rebind(uint64_t id, LoomRigBinding binding, const LoomRigJoint *_Nonnull joints, size_t joint_count,
                         const uint32_t *_Nonnull indices, size_t index_count,
                         const LoomRigSpringInput *_Nonnull springs, size_t spring_count);
uint32_t loom_rig_update_springs(uint64_t id, const LoomRigSpring *_Nonnull springs, size_t count);
uint32_t loom_rig_spring_bindings(uint64_t id, LoomRigSpringBinding *_Nonnull output, size_t count);
LoomRigMotion loom_rig_step_locomotion(uint64_t id, LoomRigLocomotion frame);
LoomRigPlayback loom_rig_release_locomotion(uint64_t id, LoomRigOptionalFloat speed);
LoomRigQueries loom_rig_prepare(uint64_t id, LoomRigFrame frame, const LoomRigPose *_Nonnull animated, size_t count);
LoomRigResult loom_rig_finish(uint64_t id, const LoomRigHit *_Nonnull hits, size_t hit_count,
                              LoomRigPose *_Nonnull output, size_t count);
LoomRigResult loom_rig_apply(uint64_t id, LoomRigFrame frame, const LoomRigPose *_Nonnull animated, size_t animated_count,
                             LoomRigPose *_Nonnull output, size_t count);
uint32_t loom_rig_globals(uint64_t id, LoomRigMatrix *_Nonnull output, size_t count);
uint32_t loom_rig_chains(uint64_t id, LoomRigChain *_Nonnull output, size_t count);
LoomRigQuaternion loom_rig_from_to(LoomRigVector from, LoomRigVector to);

#endif
