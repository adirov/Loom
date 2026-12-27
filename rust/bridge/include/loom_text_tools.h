#ifndef LOOM_TEXT_TOOLS_H
#define LOOM_TEXT_TOOLS_H

#include "loom_bridge.h"

uint32_t loom_text_links(const uint16_t *_Nonnull text, size_t length, uint32_t *_Nonnull answer, size_t count);
size_t loom_text_link_batch(const uint16_t *_Nonnull text, size_t length, size_t start, void *_Nonnull answer, size_t count);
bool loom_text_has_complete_link_tail(const uint16_t *_Nonnull text, size_t length, size_t start, size_t end);

typedef struct { size_t old_start, old_end, new_start, new_end; } LoomTextWindow;

LoomTextWindow loom_text_window(const uint16_t *_Nonnull old, size_t old_count, const uint16_t *_Nonnull next, size_t new_count, bool spaces);
uint32_t loom_text_pairs(const uint16_t *_Nonnull old, size_t old_count, const uint16_t *_Nonnull next, size_t new_count, LoomTextWindow window, bool whole, uint32_t *_Nonnull matches, size_t count);

typedef struct {
    int64_t offset, length;
    size_t replacement_start, replacement_end;
} LoomTextEditMark;
// replacement_end < replacement_start means there is no replacement.
LoomBridgeAnswer loom_text_edits(const uint8_t *_Nullable text, size_t length, const LoomTextEditMark *_Nullable marks, size_t count, const uint8_t *_Nullable replacements, size_t replacement_count);
typedef bool (*LoomTextDirection)(void *_Nonnull context, size_t line, size_t start, size_t end);
LoomBridgeAnswer loom_field_text_runs(const uint8_t *_Nullable text, size_t length, const int64_t *_Nullable starts, size_t count, void *_Nonnull context, LoomTextDirection _Nonnull direction);

#endif
