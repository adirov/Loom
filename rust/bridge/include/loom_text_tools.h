#ifndef LOOM_TEXT_TOOLS_H
#define LOOM_TEXT_TOOLS_H

#include "loom_bridge.h"

const char *_Nullable loom_editor_command(bool mac, bool windows, uint16_t code, uint8_t letter, uint32_t flags);
const char *_Nullable loom_field_key_name(const char *_Nonnull selector, size_t length);

intptr_t loom_text_glyph_count(const uint8_t *_Nonnull text, size_t length);
uint32_t loom_text_links(const uint16_t *_Nonnull text, size_t length, uint32_t *_Nonnull answer, size_t count);
size_t loom_text_link_batch(const uint16_t *_Nonnull text, size_t length, size_t start, void *_Nonnull answer, size_t count);
bool loom_text_has_complete_link_tail(const uint16_t *_Nonnull text, size_t length, size_t start, size_t end);

typedef struct { bool copy, move, generic; } LoomDropOffer;
typedef struct { bool copy, move, remove; } LoomDragOffer;
typedef struct {
    size_t destination, source, start, length;
    bool grouped, erase, restore, finished, accepted;
} LoomDropTransfer;
LoomDropOffer loom_drop_local(uint32_t flags);
LoomDragOffer loom_drag_offer(bool within, bool editable);
uint8_t loom_drop_action(bool copy, bool move, bool generic, bool same);
bool loom_drop_inside(size_t index, intptr_t start, size_t count);
intptr_t loom_drop_target(size_t index, intptr_t start, size_t count, bool same);
bool loom_drop_removed(intptr_t start, size_t count, bool moved, size_t length);
size_t loom_drop_after(size_t index, size_t start, size_t count);
intptr_t loom_drop_follow(size_t start, size_t count, size_t location, size_t length, intptr_t delta);
LoomDropTransfer loom_drop_begin(size_t index, intptr_t start, size_t count, bool moving, size_t length);
LoomDropTransfer loom_drop_reply(LoomDropTransfer step, bool accepted);
bool loom_text_service(bool sends, bool send_ok, bool returns, bool return_ok, bool selected, bool editable);

typedef struct { size_t left, top, width, height, bytes; } LoomTextMask;
LoomTextMask loom_text_mask(uint8_t *_Nonnull data, size_t length, size_t width, size_t height, size_t stride, bool colored);
bool loom_text_masks_touch(const uint8_t *_Nonnull first, size_t count, size_t width, size_t height,
                           const uint8_t *_Nonnull second, size_t length, size_t other_width, size_t other_height, intptr_t dx, intptr_t dy);
typedef struct { intptr_t x, y; double fraction, rise; uint32_t key; } LoomGlyphPosition;
LoomGlyphPosition loom_text_position(uint16_t glyph, double x, double y, double height, uint32_t steps, double color_offset);

#define LOOM_TEXT_SAVE 1u
#define LOOM_TEXT_CONFIGURE 2u
#define LOOM_TEXT_SELECT 3u
#define LOOM_TEXT_QUOTES 4u
#define LOOM_TEXT_BACKGROUNDS 5u
#define LOOM_TEXT_HOST 6u
#define LOOM_TEXT_INSIDE 7u
#define LOOM_TEXT_OUTSIDE 8u
#define LOOM_TEXT_LINES 9u
#define LOOM_TEXT_STRIKES 10u
#define LOOM_TEXT_UNDERLINES 11u
#define LOOM_TEXT_RESTORE 12u
#define LOOM_TEXT_IMAGES 13u
#define LOOM_TEXT_STEP_LIMIT 12

typedef struct {
    bool hosted, isolated, selection, quotes, backgrounds, spoilers, shown, only, piece, strikes, underlined, images;
} LoomTextPaint;
size_t loom_text_steps(LoomTextPaint paint, uint32_t *_Nonnull steps, size_t capacity);

#define LOOM_TEXT_SKIP 0u
#define LOOM_TEXT_LINE 1u
#define LOOM_TEXT_RUNS 2u
#define LOOM_TEXT_COLOR 3u
#define LOOM_TEXT_SPLIT 4u
#define LOOM_TEXT_RECOLOR 5u
typedef struct { size_t start, length; } LoomPaintRange;
typedef struct {
    LoomPaintRange span;
    double top, bottom, min_y, max_y;
    bool drifts, truncated, recolor, native_inks;
} LoomPaintLine;
typedef struct { uint32_t mode; intptr_t index; bool save; } LoomLinePaint;
LoomLinePaint loom_text_line_paint(LoomPaintLine line, const LoomPaintRange *_Nonnull colors, size_t count);
typedef struct { double x, y, width, height; } LoomPaintBounds;
LoomPaintBounds loom_text_image_place(LoomPaintBounds frame, size_t width, size_t height, double image_scale, double scale, bool shown, bool only, bool spoiler);

typedef struct { LoomPaintBounds shape, clip; } LoomPaintMask;
typedef struct { LoomPaintBounds frame; uint32_t color; } LoomPaintRow;
typedef struct {
    LoomPaintMask full, left, right;
    LoomPaintBounds middle;
    LoomPaintRow head, body, tail;
    bool split;
} LoomPaintFigure;
LoomPaintFigure loom_text_figure(LoomPaintBounds frame, double width, double height, double scale, double radius, double columns, bool header, uint32_t color);

typedef struct { bool live, visible, background, attached; } LoomTextPlayback;
LoomTextPlayback loom_text_playback(bool visible, bool foreground, bool covered, bool background, size_t hosts);
typedef struct { double since; intptr_t budget; bool held, changed; } LoomTextStart;
LoomTextStart loom_text_start(bool playing, bool playable, bool leaves, double since, double now, double dwell, intptr_t budget);

typedef struct { int64_t index; double x, advance; } LoomPieceGlyph;
typedef struct { size_t start, end; double left, right; } LoomPieceSpan;
size_t loom_text_piece_spans(const LoomPieceGlyph *_Nonnull glyphs, size_t count, int64_t start, int64_t end, bool slabs, bool token, double edge, LoomPieceSpan *_Nonnull spans);
typedef struct { double x, y, width, height; } LoomPieceClip;
LoomPieceClip loom_text_piece_clip(double left, double right, double edge, double origin, double scale, double offset, double inverse, bool underline, double y, double height);

typedef struct {
    uint64_t action, discarded;
    size_t level;
    bool applying, undo, redo;
} LoomHistoryState;
size_t loom_history_limit(void);
uint64_t loom_history_owner(void);
uint64_t loom_history_new(void);
bool loom_history_continues(uint8_t kind, uint8_t prior, intptr_t end, size_t start, size_t length, bool empty);
LoomHistoryState loom_history_group(uint64_t id, bool begin);
LoomHistoryState loom_history_add(uint64_t id, uint64_t owner, uint64_t action);
LoomHistoryState loom_history_remove(uint64_t id, uint64_t owner);
LoomHistoryState loom_history_start(uint64_t id, bool undo);
LoomHistoryState loom_history_next(uint64_t id);
uint64_t loom_history_discarded(uint64_t id);

typedef struct { size_t old_start, old_end, new_start, new_end; } LoomTextWindow;

LoomTextWindow loom_text_window(const uint16_t *_Nonnull old, size_t old_count, const uint16_t *_Nonnull next, size_t new_count, bool spaces);
LoomTextWindow loom_text_commit_window(const uint16_t *_Nonnull old, size_t old_count, const uint16_t *_Nonnull next, size_t new_count, size_t start, size_t length);
LoomTextWindow loom_text_mark_ranges(size_t total, intptr_t start, intptr_t length, size_t fallback, size_t count,
                                    size_t inserted, intptr_t clause, intptr_t span);
uint32_t loom_text_pairs(const uint16_t *_Nonnull old, size_t old_count, const uint16_t *_Nonnull next, size_t new_count, LoomTextWindow window, bool whole, uint32_t *_Nonnull matches, size_t count);

typedef struct {
    int64_t offset, length;
    size_t replacement_start, replacement_end;
} LoomTextEditMark;
// replacement_end < replacement_start means there is no replacement.
LoomBridgeAnswer loom_text_edits(const uint8_t *_Nullable text, size_t length, const LoomTextEditMark *_Nullable marks, size_t count, const uint8_t *_Nullable replacements, size_t replacement_count);
LoomBridgeAnswer loom_field_text_runs(const uint8_t *_Nullable text, size_t length, const int64_t *_Nullable starts, size_t count, const int64_t *_Nullable backwards, size_t backwards_count);

#endif
