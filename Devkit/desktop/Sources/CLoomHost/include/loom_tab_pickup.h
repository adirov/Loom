#include "loom_host.h"

bool loom_tab_pickup(uint64_t handle, double time, LoomSeconds values);
static inline bool loom_tab_pickup_copy(uint64_t handle, double time, double *_Nonnull values, size_t count) {
    return loom_tab_pickup(handle, time, (LoomSeconds){values, count});
}
