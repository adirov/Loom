#include "loom_host.h"

uint64_t loom_panel_draws(void);

typedef struct { size_t cell; double x, y, scale, turn, red, green, blue, alpha; } LoomPanelSpark;
typedef struct { size_t end; double side; } LoomPanelCell;
typedef struct { size_t cells, sparks, bytes; uint32_t tints; bool sprite, additive; } LoomPanelEmission;
typedef struct { LoomPanelCell *_Nonnull data; size_t length; } LoomPanelCells;
typedef struct { LoomPanelSpark *_Nonnull data; size_t length; } LoomPanelSparks;

LoomPanelEmission loom_panel_emission(uint64_t handle, size_t instance, LoomPanelCells cells, LoomPanelSparks sparks, LoomMaskBuffer names);
static inline LoomPanelEmission loom_panel_emission_copy(uint64_t handle, size_t instance, LoomPanelCell *_Nonnull cells, size_t cellCount, LoomPanelSpark *_Nonnull sparks, size_t sparkCount, uint8_t *_Nonnull names, size_t bytes) {
    return loom_panel_emission(handle, instance, (LoomPanelCells){cells, cellCount}, (LoomPanelSparks){sparks, sparkCount}, (LoomMaskBuffer){names, bytes});
}
