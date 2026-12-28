#ifndef LOOM_LANGUAGE_SERVER_H
#define LOOM_LANGUAGE_SERVER_H

#include "loom_bridge.h"

uint32_t loom_cli_run(uint64_t unused, const uint8_t *_Nonnull launch, size_t length, uint8_t *_Nonnull code, size_t count);

#endif
