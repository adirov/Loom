#ifndef LOOM_SHOWN_TEXT_H
#define LOOM_SHOWN_TEXT_H
#include "loom_scroll.h"
typedef struct { intptr_t start, end; } LoomShownRange;
typedef struct { intptr_t start, length; LoomControlRect box; intptr_t line; } LoomShownGlyph;
LoomBridgeAnswer loom_find_segments(const LoomShownGlyph *_Nonnull glyphs, size_t count);
size_t loom_find_glyphs(const LoomShownGlyph *_Nonnull glyphs, size_t count, intptr_t start, intptr_t length, bool join, LoomShownGlyph *_Nonnull result, size_t capacity);
uint8_t loom_shown_unit(intptr_t clicks, bool whole);
LoomShownRange loom_shown_extend(intptr_t start, intptr_t end, intptr_t index);
bool loom_shown_pressed(double x, double y, double px, double py);
LoomControlRect loom_shown_origin(LoomControlRect content, double width, double height, bool center, bool end);
uint8_t loom_find_omission(bool laid, bool secret, bool empty, bool displayed, bool plain);
bool loom_find_entry(bool current, intptr_t index, intptr_t count, intptr_t start, intptr_t length, intptr_t limit);
bool loom_shown_holds(intptr_t start, intptr_t length, intptr_t limit);
LoomShownRange loom_shown_range(const uint8_t *_Nonnull text, size_t count, intptr_t offset, bool utf16, bool paragraph);
LoomBridgeAnswer loom_shown_copy(const uint8_t *_Nonnull text, size_t count, intptr_t start, intptr_t end, bool utf16);
LoomBridgeAnswer loom_shown_matches(const uint8_t *_Nonnull text, size_t count, const uint8_t *_Nonnull query, size_t length);
#endif
