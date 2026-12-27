#ifndef LOOM_PHYSICS_2D_H
#define LOOM_PHYSICS_2D_H

#include "loom_bridge.h"

LoomBridgeAnswer loom_physics_2d_open(void);
uint32_t loom_physics_2d_run(uint64_t id, const uint32_t *_Nonnull commands, size_t count, uint32_t *_Nonnull answer, size_t length);
LoomBridgeAnswer loom_physics_2d_list(uint64_t id, uint32_t what);

#endif
