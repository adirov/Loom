#ifndef LOOM_TEXT_TOOLS_H
#define LOOM_TEXT_TOOLS_H

#include "loom_bridge.h"

const char *_Nullable loom_editor_command(bool mac, bool windows, uint16_t code, uint8_t letter, uint32_t flags);
size_t loom_field_key_count(void);
const char *_Nonnull loom_field_key_selector(size_t index);
const char *_Nonnull loom_field_key_value(size_t index);

typedef struct { intptr_t start, length, base, font, kern, ink, strike, underline; } LoomSpanFields;
size_t loom_span_plan(intptr_t length, const LoomSpanFields *_Nonnull marks, size_t count, LoomSpanFields *_Nonnull output, size_t capacity);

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

typedef struct {
    intptr_t location, length, style;
    double distance;
    bool isWhitespace, isTab, isToken, hasColor, isHardBreak, blank, allowed;
} LoomShapedCluster;
typedef struct { uint32_t value; bool opens, closes; } LoomBreakScalar;
typedef struct { size_t unchanged; bool tabs; } LoomClusterBreaks;
typedef struct { size_t end; bool checkTabs; } LoomClusterFit;
typedef struct { double lower, upper; } LoomClusterWidths;
LoomClusterBreaks loom_cluster_prepare(LoomShapedCluster *_Nonnull clusters, size_t count, size_t kept,
                                       const uint16_t *_Nonnull units, size_t length, intptr_t offset,
                                       const intptr_t *_Nonnull breaks, size_t total,
                                       const LoomBreakScalar *_Nonnull fallback, size_t scalars);
typedef struct { intptr_t end, level, paragraph; } LoomBidiPart;
typedef struct { size_t first, end; intptr_t length; bool checkTabs; } LoomLineRange;
intptr_t loom_cluster_unchanged(const LoomBidiPart *_Nonnull parts, size_t count, const LoomBidiPart *_Nonnull earlier, size_t total);
bool loom_cluster_rtl(const LoomBidiPart *_Nonnull parts, size_t count, intptr_t start);
uint32_t loom_cluster_levels(const LoomBidiPart *_Nonnull parts, size_t count, const LoomShapedCluster *_Nonnull clusters, size_t total, size_t first, intptr_t *_Nonnull out, size_t length);
size_t loom_cluster_index(const LoomShapedCluster *_Nonnull clusters, size_t count, intptr_t start);
LoomLineRange loom_cluster_line(const LoomShapedCluster *_Nonnull clusters, size_t count, const LoomBidiPart *_Nonnull parts, size_t total, intptr_t length, intptr_t start, double width, bool wrap);
typedef struct {
    double size, kern;
    bool design, name, style, markdown, truncation, sized;
} LoomTextFontInfo;
size_t loom_text_span_font(const uint8_t *_Nonnull data, size_t count, bool scalar, uint32_t *_Nonnull out, size_t length);
typedef struct { size_t clusters, lines, ink, spans; double padding; } LoomTextLimits;
typedef struct { double x, y, width, height; } LoomTextInkBounds;
typedef struct { bool drawing, rounded, shape; } LoomTextMeasurement;
LoomTextLimits loom_text_limits(void);
double loom_text_ink_scale(double scale);
double loom_text_container(double width);
double loom_text_width(double width);
int64_t loom_text_limit(int64_t count);
LoomTextInkBounds loom_text_outline(double x, double y, double width, double height, double scale);
LoomTextMeasurement loom_text_measurement(const char *_Nonnull key, size_t length, bool spans, bool rendered);
double loom_text_answer_width(LoomTextMeasurement plan, double width, double height, int64_t lines);
double loom_text_font_size(double n);
LoomTextFontInfo loom_text_font(double n, double kern, size_t name, size_t style, size_t markdown, const uint8_t *_Nonnull design, size_t d, const uint8_t *_Nonnull truncation, size_t t);
LoomBridgeAnswer loom_text_feature_tags(uint64_t reserved, const uint8_t *_Nonnull data, size_t count);
LoomBridgeAnswer loom_text_weights(uint64_t options, const uint8_t *_Nonnull data, size_t count);
LoomClusterFit loom_cluster_fit(const LoomShapedCluster *_Nonnull clusters, size_t count, size_t start,
                                double width, bool rtl, bool wrap);
size_t loom_cluster_retreat(const LoomShapedCluster *_Nonnull clusters, size_t count, size_t start, size_t end);
LoomClusterWidths loom_cluster_widths(const LoomShapedCluster *_Nonnull clusters, size_t count, size_t start,
                                      const intptr_t *_Nonnull ends, size_t lines, double width);

typedef struct { size_t left, top, width, height, bytes; } LoomTextMask;
LoomTextMask loom_text_mask(uint8_t *_Nonnull data, size_t length, size_t width, size_t height, size_t stride, bool colored);
bool loom_text_masks_touch(const uint8_t *_Nonnull first, size_t count, size_t width, size_t height,
                           const uint8_t *_Nonnull second, size_t length, size_t other_width, size_t other_height, intptr_t dx, intptr_t dy);
typedef struct { intptr_t x, y; double fraction, rise; uint32_t key; } LoomGlyphPosition;
LoomGlyphPosition loom_text_position(uint16_t glyph, double x, double y, double height, uint32_t steps, double color_offset);

typedef struct { double width, trailing, start; bool containsRTL, startsRTL; } LoomLabelMetrics;
void loom_label_tabs(LoomShapedCluster *_Nonnull clusters, size_t count, bool rtl);
bool loom_label_settle(const LoomShapedCluster *_Nonnull clusters, size_t count, size_t start, bool rtl,
                       intptr_t *_Nonnull levels, size_t length);
LoomLabelMetrics loom_label_measure(const LoomShapedCluster *_Nonnull clusters, size_t count,
                                    size_t start, size_t length, bool rtl, const intptr_t *_Nonnull levels,
                                    size_t directions, size_t *_Nonnull order);

typedef struct { intptr_t limit; uint8_t mode; bool wraps; } LoomLabelStack;
typedef struct {
    double advance, height, first, ltr, rtl;
    intptr_t containsAt;
    bool skipLeading;
} LoomLabelPlacement;
typedef struct { size_t head, tail; intptr_t level; } LoomLabelClip;

#define LOOM_LABEL_STOP 0u
#define LOOM_LABEL_WHOLE 1u
#define LOOM_LABEL_LAST 2u
#define LOOM_LABEL_MEASURE 3u
#define LOOM_LABEL_COMPOSED 4u
#define LOOM_LABEL_FIT 5u
#define LOOM_LABEL_WRAP 6u

uint32_t loom_label_step(LoomLabelStack stack, intptr_t line, intptr_t remaining, intptr_t count);
LoomLabelPlacement loom_label_placement(LoomLabelStack stack, size_t lines, uint8_t alignment,
                                         double height, double spacing, double lift);
typedef struct {
    intptr_t start, length, id;
    double padding, trailing, header, headerWidth;
    bool measured;
} LoomLayoutBlock;
typedef struct {
    intptr_t length, limit;
    double width, lineHeight, spacing, lift, offset, flush, cutWidth, cutHeight;
    bool leadingCut, hasCut, quote, clips, textView;
} LoomBlockOptions;
typedef struct {
    intptr_t index, start, length;
    double y, width, height;
} LoomBlockBackdrop;
typedef struct {
    intptr_t start, index;
    double baseline, leading, room, extra, minimum;
    bool opens, fit, skipBreak;
} LoomBlockSlot;
typedef struct {
    LoomBlockSlot slot;
    LoomBlockBackdrop backdrop;
    intptr_t rows;
    double width, height, inset, boxWidth, lineWidth, flush;
    bool ordered, changed, merged, done, truncated;
} LoomBlockFlow;
LoomBlockFlow loom_block_begin(LoomBlockOptions options, const LoomLayoutBlock *_Nonnull blocks, size_t count);
bool loom_block_advance(LoomBlockFlow *_Nonnull flow, LoomBlockOptions options, const LoomLayoutBlock *_Nonnull blocks,
                        size_t count, intptr_t length, double width, bool rtl);

double loom_label_lift(double height, double spacing, double cap, double referenceHeight, double referenceCap);
double loom_label_cut_width(double width, double limit, double measured, size_t attempt);
#define LOOM_LABEL_FITS 0u
#define LOOM_LABEL_CLIPPED 1u
#define LOOM_LABEL_MARK_ONLY 2u
uint32_t loom_label_last(double ink, double width, double room, double mark);
LoomLabelClip loom_label_clip(const LoomShapedCluster *_Nonnull clusters, size_t count, const intptr_t *_Nonnull levels,
                              size_t length, double room, uint8_t truncation, bool rtl);

typedef struct {
    intptr_t location, length, style, logical;
    double x, advance;
    bool isRightToLeft, isToken, hasColor;
} LoomPlacedGlyph;
typedef struct { double primary, secondary; } LoomLabelCaret;
typedef struct { double min, max; bool found; } LoomLabelExtent;
typedef struct { intptr_t location, length; double min, max; bool isRightToLeft, isToken; } LoomLabelRun;
typedef struct { intptr_t location; bool found; } LoomLabelHit;
typedef struct { double y; intptr_t location, length; } LoomLabelRow;
intptr_t loom_label_place(const LoomShapedCluster *_Nonnull clusters, size_t count, bool rtl, const intptr_t *_Nonnull levels,
                          size_t directions, const size_t *_Nonnull order, double start, LoomPlacedGlyph *_Nonnull placed);
bool loom_glyph_plain(uint16_t unit);
bool loom_glyph_reuse(const char *_Nonnull text, size_t length, const intptr_t *_Nonnull borders, size_t count);
LoomLabelCaret loom_label_caret(const LoomPlacedGlyph *_Nonnull placed, size_t count, size_t logical,
                                intptr_t location, intptr_t length, intptr_t index);
intptr_t loom_label_character(const LoomPlacedGlyph *_Nonnull placed, size_t count, double x, intptr_t fallback);
LoomLabelHit loom_label_glyph(const LoomPlacedGlyph *_Nonnull placed, size_t count, double x);
LoomLabelExtent loom_label_extent(const LoomPlacedGlyph *_Nonnull placed, size_t count, intptr_t location, intptr_t length);
intptr_t loom_label_runs(const LoomPlacedGlyph *_Nonnull placed, size_t count, LoomLabelRun *_Nonnull runs);
intptr_t loom_label_row_at(const LoomLabelRow *_Nonnull rows, size_t count, double y);
intptr_t loom_label_row_of(const LoomLabelRow *_Nonnull rows, size_t count, intptr_t index, intptr_t length);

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
LoomPaintBounds loom_letter_frame(double x, double y, double lead, double baseline, double left, double right, double ascent, double descent);
typedef struct { double x, y, a, b, c, d, tx, ty; } LoomLetterTurn;
LoomLetterTurn loom_letter_turn(LoomPaintBounds frame, double dx, double dy, double cosine, double sine);
LoomPaintBounds loom_inline_band(double left, double right, double ascent, double descent, double x, double y, bool emoji, double height, bool fixed, double font_height);
LoomPaintBounds loom_inline_picture(LoomPaintBounds frame, double width, double height);
LoomPaintBounds loom_inline_pixels(LoomPaintBounds frame, double scale);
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

typedef struct { size_t start, end; double x, baseline, ascent, descent; bool mixed; } LoomTextMorphLine;
typedef struct { size_t width, height; double scale, outset_x, outset_y; } LoomTextMorphRaster;
typedef struct { size_t old_units, new_units, old_lines, new_lines; bool keeps_lines; } LoomTextMorphSize;
typedef struct { LoomTextWindow redrawn, lines; bool whole; } LoomTextMorphEdit;
typedef struct { uint32_t place; LoomPaintBounds frame, contents; double x, y; } LoomTextMorphSlice;
typedef struct { size_t unit, line; double x, y, width, height; int64_t style; } LoomTextMorphLetter;
typedef struct { double x, y, scale, opacity; } LoomTextMorphPose;
typedef struct { uint32_t role; bool kept; size_t index; LoomTextMorphPose from, to; bool eases; double travel, travel_delay, fade, fade_delay; } LoomTextMorphTrack;
typedef struct {
    size_t old_units, new_units, old_letters, new_letters;
    LoomTextWindow window;
    uint32_t mode;
    double x, y, duration, delay;
    bool recolors, curved, springs;
} LoomTextMorphChange;
typedef struct { size_t count; double total, fade_out, lead, fade_in; } LoomTextMorphTiming;

bool loom_page_text_slides(uint64_t id, uint32_t instance);
LoomTextMorphEdit loom_text_morph_edit(const uint16_t *_Nonnull units, size_t count, const LoomTextMorphLine *_Nonnull lines, size_t line_count, LoomTextMorphSize size);
intptr_t loom_text_morph_slices(const uint16_t *_Nonnull units, size_t count, const LoomTextMorphLine *_Nonnull lines, size_t line_count, const double *_Nonnull carets, size_t caret_count,
                                LoomTextMorphSize size, LoomTextMorphRaster old, LoomTextMorphRaster next, double x, double y, bool bands, LoomTextMorphSlice *_Nonnull output, size_t capacity);
LoomTextMorphTiming loom_text_morph_tracks(const uint16_t *_Nonnull units, size_t count, const LoomTextMorphLetter *_Nonnull letters, size_t letter_count, const double *_Nonnull kept, size_t kept_count,
                                           LoomTextMorphChange change, LoomTextMorphTrack *_Nonnull output, size_t capacity);

typedef struct {
    int64_t offset, length;
    size_t replacement_start, replacement_end;
} LoomTextEditMark;
// replacement_end < replacement_start means there is no replacement.
LoomBridgeAnswer loom_text_edits(const uint8_t *_Nullable text, size_t length, const LoomTextEditMark *_Nullable marks, size_t count, const uint8_t *_Nullable replacements, size_t replacement_count);
LoomBridgeAnswer loom_field_text_runs(const uint8_t *_Nullable text, size_t length, const int64_t *_Nullable starts, size_t count, const int64_t *_Nullable backwards, size_t backwards_count);

typedef struct { size_t start, end; bool updateTyping; } LoomEditorSelection;
size_t loom_editor_guess_count(size_t count);
size_t loom_editor_run_end(size_t start, size_t prefix);
int8_t loom_editor_allows(const uint8_t *_Nullable name, size_t length, bool editable, size_t textLength, bool speaking);
bool loom_editor_valid_lookup(const uint8_t *_Nullable text, size_t length);
size_t loom_editor_replacement_order(const size_t *_Nullable pairs, size_t count, size_t scopeStart, size_t scopeLength, uint32_t *_Nullable out);
LoomEditorSelection loom_editor_selection(size_t initialStart, size_t initialLength, size_t scopeStart, size_t scopeLength, const size_t *_Nullable edits, size_t count);

#endif
