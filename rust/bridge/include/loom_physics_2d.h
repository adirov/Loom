#ifndef LOOM_PHYSICS_2D_H
#define LOOM_PHYSICS_2D_H

#include "loom_bridge.h"

typedef struct { float x, y; } LoomPhysicsPoint;

typedef struct {
    double width, height, corner;
    float rotation, scale, x, y;
    uint32_t category, mask;
    bool circle;
} LoomPhysicsPlacement;

typedef struct {
    size_t cap, bodies;
    double fps, steps;
    size_t gameBodies;
    double gameFPS, gameSteps;
    bool limited, games;
} LoomPhysicsLimits;

typedef struct {
    uint64_t seed;
    double display;
    size_t count, substeps;
    float scale, gx, gy, inertia, hz;
    bool bounds, paused, animations, continuous;
} LoomPhysicsSettings;

typedef struct {
    float radius;
    uint8_t kind;
    bool sensor, oneWay;
} LoomPhysicsCollider;

typedef struct {
    float x, y, rounded;
    bool valid;
} LoomPhysicsOutline;

typedef struct {
    LoomPhysicsCollider collider;
    float x, y, angle, vx, vy, spin, linear, angular, gravity;
    float density, friction, restitution, rolling, breakImpulse;
    float ax, ay, bx, by, radius;
    uint32_t category, mask;
    uint8_t kind, geometry;
    bool platformer, drag, fixedRotation, bullet, oneWay, events;
} LoomPhysicsPlan;

LoomPhysicsSettings loom_physics_settings(const uint8_t *bytes, size_t length, LoomPhysicsLimits limits);
LoomPhysicsPlan loom_physics_plan(const uint8_t *bytes, size_t length, LoomPhysicsPlacement place);
LoomPhysicsOutline loom_physics_outline(LoomPhysicsCollider spec, double width, double height, float scale, bool circle, double corner);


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

typedef struct {
    int32_t owner, target;
    float scale, point[2];
    size_t freeJoints, limit;
    bool anchored, round, targetRound;
} LoomLinkAttachment;

typedef struct {
    LoomBridgeAnswer handle;
    size_t joints, links;
    float origin[2], base[2], half, width, strength;
    bool follows, coupled;
} LoomLinkInstalled;

typedef struct {
    int32_t body;
    uint32_t steps;
    float x, y, speed, acceleration, facing;
    uint8_t horizontal, active, gliding, arrived;
} LoomDrive;

typedef struct {
    int32_t body;
    float scale, hz, x, y, speed, acceleration;
    bool horizontal, glide, automatic;
} LoomDrivePlan;

LoomDrive loom_drive_plan(uint64_t world, LoomDrive old, LoomDrivePlan request);
bool loom_drive_step(uint64_t world, LoomDrive *_Nonnull entries, size_t count, float scale, float step, bool gliding);

LoomLinkInstalled loom_link_install(uint64_t world, LoomLinkAttachment attachment, const uint8_t *_Nonnull spec, size_t count);
uint32_t loom_link_ids(uint64_t id, int32_t *_Nonnull output, size_t count);
float loom_link_solve(uint64_t world, uint64_t id, float step);

typedef struct {
    double size[2], target[2];
    float velocity[2];
    bool hasTarget;
} LoomCameraFrame2D;

typedef struct { bool moving, started; } LoomCameraMotion2D;
typedef struct { double x, y; bool valid; } LoomCameraPoint2D;

typedef struct {
    LoomBridgeAnswer state;
    float fixed[2], bounds[4], deadZone[2], lookAhead[2], smoothing, leadSmoothing, shake, decay, zoom;
    bool hasFixed, bounded;
    LoomCameraMotion2D motion;
} LoomCameraProfile2D;

LoomCameraProfile2D loom_camera2d_open(uint64_t previous, const uint8_t *_Nonnull spec, size_t count, double width, double height,
                                       LoomCameraFrame2D frame, uint64_t seed, bool paused);
LoomCameraMotion2D loom_camera2d_step(uint64_t id, LoomCameraFrame2D frame, float dt);
LoomCameraMotion2D loom_camera2d_resize(uint64_t id, LoomCameraFrame2D frame, bool paused);
LoomCameraMotion2D loom_camera2d_shake(uint64_t id, float amount);
LoomCameraPoint2D loom_camera2d_show(uint64_t id, LoomCameraFrame2D frame, float alpha, double scale);
LoomCameraPoint2D loom_camera2d_size(double width, double height);
LoomCameraPoint2D loom_camera2d_measure(uint64_t id, double x, double y, double scale);

LoomControllerOpened loom_controller_open(LoomControllerSetup setup, const uint8_t *_Nonnull spec, size_t count);
LoomControllerInput loom_controller_keys(const uint8_t *_Nonnull keys, size_t count);
LoomControllerState loom_controller_step(uint64_t id, uint64_t world, float dt, bool keys, LoomControllerInput input, LoomControllerInput held);
LoomControllerState loom_controller_velocity(uint64_t id, float x, float y, float scale, bool add);
LoomControllerRecord loom_controller_record(uint64_t id, float x, float y, float scale);

typedef struct {
    int64_t x, y, width, height, outWidth, outHeight;
} LoomPixelRegion;

typedef struct {
    uint64_t id;
    uint32_t first;
    int64_t width, height, columns, count, margin, spacing;
} LoomTileAtlas;

typedef struct {
    int64_t width, height, tileWidth, tileHeight;
    size_t index;
    LoomPixelRegion region;
} LoomTileChunk;

typedef struct {
    int64_t width, height;
    LoomBridgeAnswer rgba;
} LoomTileImage;

LoomBridgeAnswer loom_pixels_atlas(int64_t width, int64_t height, const uint8_t *_Nonnull rgba, size_t length);
bool loom_pixels_sprite(uint64_t atlas, LoomPixelRegion region, bool flip, uint8_t *pixels, size_t length);
LoomBridgeAnswer loom_pixels_chunk(LoomTileChunk request, const LoomTileAtlas *_Nonnull sets, size_t count);
uint32_t loom_pixels_layer(uint64_t id, int64_t width, int64_t height, float opacity, const uint32_t *_Nonnull gids, size_t count);
LoomTileImage loom_pixels_finish(uint64_t id);

LoomBridgeAnswer loom_physics_2d_open(void);
uint32_t loom_physics_2d_run(uint64_t id, const uint32_t *_Nonnull commands, size_t count, uint32_t *_Nonnull answer, size_t length);
uint32_t loom_physics_2d_bodies(uint64_t id, const uint32_t *_Nonnull commands, size_t count, LoomPhysicsBody *_Nonnull bodies, size_t slots);
LoomBridgeAnswer loom_physics_2d_list(uint64_t id, uint32_t what);

#endif
