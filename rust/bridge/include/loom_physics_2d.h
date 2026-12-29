#ifndef LOOM_PHYSICS_2D_H
#define LOOM_PHYSICS_2D_H

#include "loom_bridge.h"

typedef struct { float x, y; } LoomPhysicsPoint;

typedef struct {
    LoomPhysicsPoint origin, turn, center, center_before, turn_before, local_center, velocity;
    float spin, mass, inertia;
    uint32_t flags;
} LoomPhysicsBody;

typedef struct {
    double width, height;
    float x, y, scale;
    int32_t body;
    uint32_t category, mask;
} LoomControllerSetup;

typedef struct {
    float walk;
    bool jump, down;
} LoomControllerInput;

typedef struct {
    float facing, landingSpeed;
    uint8_t motion;
    bool grounded, landed, jumped;
} LoomControllerState;

typedef struct {
    double x, y, vx, vy, coyote;
    int64_t wall;
    int32_t facing;
    bool grounded;
} LoomControllerRecord;

typedef struct {
    LoomBridgeAnswer handle;
    LoomControllerState state;
    bool keys;
} LoomControllerOpened;

LoomControllerOpened loom_controller_open(LoomControllerSetup setup, const uint8_t *_Nonnull spec, size_t count);
LoomControllerInput loom_controller_keys(const uint8_t *_Nonnull keys, size_t count);
LoomControllerState loom_controller_step(uint64_t id, uint64_t world, float dt, bool keys, LoomControllerInput input, LoomControllerInput held);
LoomControllerState loom_controller_velocity(uint64_t id, float x, float y, float scale, bool add);
LoomControllerRecord loom_controller_record(uint64_t id, float x, float y, float scale);

LoomBridgeAnswer loom_physics_2d_open(void);
uint32_t loom_physics_2d_run(uint64_t id, const uint32_t *_Nonnull commands, size_t count, uint32_t *_Nonnull answer, size_t length);
uint32_t loom_physics_2d_bodies(uint64_t id, const uint32_t *_Nonnull commands, size_t count, LoomPhysicsBody *_Nonnull bodies, size_t slots);
LoomBridgeAnswer loom_physics_2d_list(uint64_t id, uint32_t what);

#endif
