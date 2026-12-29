#ifndef LOOM_COMPILER_H
#define LOOM_COMPILER_H

#include "loom_page.h"

LoomBridgeAnswer loom_compiler_run(LoomPageAsk _Nonnull ask);

LoomBridgeAnswer loom_compiler_highlight(uint64_t paged, const uint8_t *_Nonnull source, size_t length);
LoomBridgeAnswer loom_compiler_format(uint64_t line, const uint8_t *_Nonnull source, size_t length);

LoomBridgeAnswer loom_doc_index(uint64_t reserved, const uint8_t *_Nonnull source, size_t length);
LoomBridgeAnswer loom_doc_query(uint64_t index, const uint8_t *_Nonnull source, size_t length);

LoomBridgeAnswer loom_compiler_symbols(uint64_t reserved, const uint8_t *_Nonnull source, size_t length);
LoomBridgeAnswer loom_symbol_query(uint64_t symbols, const uint8_t *_Nonnull query, size_t length);

#endif
