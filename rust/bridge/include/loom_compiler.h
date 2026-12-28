#ifndef LOOM_COMPILER_H
#define LOOM_COMPILER_H

#include "loom_bridge.h"

LoomBridgeAnswer loom_compiler_highlight(uint64_t paged, const uint8_t *_Nonnull source, size_t length);
LoomBridgeAnswer loom_compiler_format(uint64_t line, const uint8_t *_Nonnull source, size_t length);

#endif
