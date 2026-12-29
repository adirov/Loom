#ifndef LOOM_POSE_H
#define LOOM_POSE_H

#include "loom_terrain_particles.h"
#include "loom_morph.h"

LoomBridgeAnswer loom_pose_demo(bool rig);
LoomBridgeAnswer loom_pose_robot(bool binary);

typedef struct {
    uint32_t joint, keys, channels;
} LoomJointTrack;

typedef struct {
    float time;
    LoomRigPose pose;
} LoomJointKey;

typedef struct {
    LoomRigPose pose;
    LoomRigMatrix inverse_bind;
    int32_t parent;
} LoomPoseJoint;

typedef struct {
    LoomRigVector lo, hi;
} LoomPoseBounds;

typedef struct {
    int32_t rank, count, joint, parentFirst;
} LoomMeshOrder;

typedef struct {
    LoomBridgeAnswer mesh;
    LoomPoseBounds bounds;
    size_t ranks;
    bool cards;
} LoomMeshInfo;

typedef struct {
    LoomBridgeAnswer poses;
    LoomPoseBounds bind, animated;
} LoomMeshSummary;

LoomBridgeAnswer loom_mesh_begin(const LoomPoseJoint *_Nonnull joints, size_t count);
LoomMeshSummary loom_mesh_finish(uint64_t id, const uint64_t *_Nonnull clips, const float *_Nonnull durations, size_t count);
LoomMeshInfo loom_mesh_prepare(uint64_t id, uint64_t morph,
                               const float *_Nonnull positions, size_t positions_count,
                               const float *_Nonnull normals, size_t normals_count,
                               const uint32_t *_Nonnull indices, size_t indices_count,
                               const float *_Nonnull uv, size_t uv_count,
                               const uint8_t *_Nonnull colors, size_t colors_count,
                               const float *_Nonnull cards, size_t cards_count,
                               const float *_Nonnull weights, size_t weights_count,
                               const uint16_t *_Nonnull joints, size_t joints_count,
                               const float *_Nonnull tracks, size_t tracks_count);
uint32_t loom_mesh_order(uint64_t id, LoomMeshOrder *_Nonnull output, size_t count);
uint32_t loom_mesh_global(uint64_t id, void *_Nonnull output, size_t count);
uint32_t loom_mesh_vertices(uint64_t id, LoomModelVertex3D *_Nonnull output, size_t count);
uint32_t loom_mesh_indices(uint64_t id, uint32_t *_Nonnull output, size_t count);
uint32_t loom_mesh_offsets(uint64_t id, uint32_t *_Nonnull output, size_t count);
uint32_t loom_mesh_bounds(uint64_t id, LoomRigVector *_Nonnull output, size_t count);

#define LOOM_POSE_BASE 0u
#define LOOM_POSE_FROM 1u
#define LOOM_POSE_WALK 2u
#define LOOM_POSE_REPLACE 3u
#define LOOM_POSE_ADD 4u

typedef struct {
    int32_t clip, root;
    float time, weight;
    uint32_t mode;
} LoomPoseSample;

typedef struct {
    int32_t clip, root;
    float weight;
    uint32_t sync, looped, additive;
} LoomAnimationTrack;

typedef struct {
    float speed;
    uint32_t count, base, layers, hits, playing, looped, active, dirty;
} LoomPlaybackStatus;

LoomBridgeAnswer loom_playback_open(const float *_Nonnull durations, size_t count);
bool loom_playback_play(uint64_t id, size_t clip, bool looped, float blend, float speed, float start);
void loom_playback_stop(uint64_t id);
void loom_playback_speed(uint64_t id, float value);
void loom_playback_time(uint64_t id, float value);
void loom_playback_walk(uint64_t id, int32_t clip, float weight);
void loom_playback_layers(uint64_t id, const LoomAnimationTrack *_Nonnull tracks, size_t count);
LoomAnimationTrack loom_playback_layer(uint64_t id, size_t index);
void loom_playback_events(uint64_t id, const float *_Nonnull times, size_t count, size_t base, size_t extra);
uint32_t loom_playback_markers(uint64_t id, uint32_t *_Nonnull indices, size_t count);
LoomPlaybackStatus loom_playback_advance(uint64_t id, float dt, size_t pending, LoomPoseSample *_Nonnull samples, size_t count);

LoomBridgeAnswer loom_pose_clip(const LoomJointTrack *_Nonnull tracks, size_t count, const float *_Nonnull values, size_t length);
uint32_t loom_pose_keys(uint64_t clip, uint32_t joint, LoomJointKey *_Nonnull output, size_t count);
uint32_t loom_pose_evaluate(uint64_t set, const LoomPoseSample *_Nonnull samples, size_t count,
                            const LoomRigPose *_Nonnull snapshot, size_t saved, LoomRigPose *_Nonnull output, size_t length);
uint32_t loom_pose_frame(uint64_t set, const LoomPoseSample *_Nonnull samples, size_t count,
                         const LoomRigPose *_Nonnull snapshot, size_t saved, LoomRigPose *_Nonnull output,
                         void *_Nonnull globals, void *_Nonnull skins, size_t length);
uint32_t loom_pose_compose(uint64_t set, const LoomRigPose *_Nonnull local, void *_Nonnull globals, size_t length);
uint32_t loom_pose_skin(uint64_t set, const void *_Nonnull globals, void *_Nonnull skins, size_t length);
uint32_t loom_pose_bounds(uint64_t set, const void *_Nonnull skins, size_t count,
                          const uint8_t *_Nonnull hidden, size_t submeshes, LoomPoseBounds *_Nonnull output);

#endif
