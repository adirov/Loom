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
    int32_t rank, size;
} LoomPoseJoint;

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
LoomBridgeAnswer loom_pose_set(const LoomPoseJoint *_Nonnull joints, size_t count, const uint64_t *_Nonnull clips, size_t length);
uint32_t loom_pose_evaluate(uint64_t set, const LoomPoseSample *_Nonnull samples, size_t count,
                            const LoomRigPose *_Nonnull snapshot, size_t saved, LoomRigPose *_Nonnull output, size_t length);

#endif
