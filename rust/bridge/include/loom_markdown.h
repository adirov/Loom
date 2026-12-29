#ifndef LOOM_MARKDOWN_H
#define LOOM_MARKDOWN_H

#include "loom_bridge.h"

#define LOOM_MARKDOWN_BOLD 1u
#define LOOM_MARKDOWN_UNICODE_17 2u
#define LOOM_MARKDOWN_UNICODE_15 4u

uint32_t loom_markdown_parse(uint64_t options, const char *_Nonnull text, size_t length, uint8_t *_Nonnull output, size_t capacity);
uint32_t loom_markdown_runs(uint64_t keep_brackets, const char *_Nonnull text, size_t length, uint8_t *_Nonnull output, size_t capacity);
uint32_t loom_markdown_marks(const uint16_t *_Nonnull text, size_t length, const size_t *_Nonnull code, size_t count, uint8_t *_Nonnull output, size_t capacity);
LoomBridgeAnswer loom_markdown_rich(uint64_t options, const char *_Nonnull text, size_t length);
LoomBridgeAnswer loom_spans_parse(uint64_t options, const uint8_t *_Nonnull spans, size_t length);
LoomBridgeAnswer loom_spans_highlight(uint64_t options, const uint8_t *_Nonnull spans, size_t length);
LoomBridgeAnswer loom_markdown_template(uint64_t options, const char *_Nonnull unique, size_t length);
LoomBridgeAnswer loom_markdown_insert(uint64_t id, const char *_Nonnull value, size_t length);
LoomBridgeAnswer loom_markdown_substitute(uint64_t id, const char *_Nonnull text, size_t length);
LoomBridgeAnswer loom_markdown_plain_runs(uint64_t id, const char *_Nonnull text, size_t length, bool marked, bool emphasize_links);

#endif
