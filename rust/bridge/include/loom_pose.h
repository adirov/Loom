#ifndef LOOM_POSE_H
#define LOOM_POSE_H

#include "loom_terrain_particles.h"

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
    LoomPoseBounds bounds;
    uint32_t submesh;
    int32_t joint;
} LoomPoseBox;

typedef struct {
    LoomPoseBounds bind;
    float least_weight, most_weight, card;
} LoomPoseReach;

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

LoomBridgeAnswer loom_pose_clip(const LoomJointTrack *_Nonnull tracks, size_t count, const float *_Nonnull values, size_t length);
uint32_t loom_pose_keys(uint64_t clip, uint32_t joint, LoomJointKey *_Nonnull output, size_t count);
LoomBridgeAnswer loom_pose_set(const LoomPoseJoint *_Nonnull joints, size_t count, const uint64_t *_Nonnull clips, size_t length,
                               const LoomPoseBox *_Nonnull boxes, size_t box_count);
uint32_t loom_pose_evaluate(uint64_t set, const LoomPoseSample *_Nonnull samples, size_t count,
                            const LoomRigPose *_Nonnull snapshot, size_t saved, LoomRigPose *_Nonnull output, size_t length);
uint32_t loom_pose_frame(uint64_t set, const LoomPoseSample *_Nonnull samples, size_t count,
                         const LoomRigPose *_Nonnull snapshot, size_t saved, LoomRigPose *_Nonnull output,
                         void *_Nonnull globals, void *_Nonnull skins, size_t length);
uint32_t loom_pose_compose(uint64_t set, const LoomRigPose *_Nonnull local, void *_Nonnull globals, size_t length);
uint32_t loom_pose_skin(uint64_t set, const void *_Nonnull globals, void *_Nonnull skins, size_t length);
uint32_t loom_pose_bounds(uint64_t set, const void *_Nonnull skins, size_t count,
                          const uint8_t *_Nonnull hidden, size_t submeshes, LoomPoseBounds *_Nonnull output);
uint32_t loom_pose_animated_bounds(uint64_t set, const float *_Nonnull durations, size_t clips,
                                   const float *_Nonnull radii, size_t joints, LoomPoseReach reach,
                                   LoomPoseBounds *_Nonnull output);

#endif
