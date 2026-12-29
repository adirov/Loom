#ifndef LOOM_CODE_EDITOR_H
#define LOOM_CODE_EDITOR_H

#include "loom_bridge.h"

typedef struct { size_t location, length; } LoomCodeSpan;
typedef struct { size_t location, removed, inserted; bool present; } LoomCodeChange;
typedef struct { LoomCodeSpan selection; size_t head, length, lines; bool undo, redo; LoomCodeChange change; } LoomCodeState;
typedef struct { LoomBridgeAnswer text; LoomCodeSpan range, selection; bool replaces, ranged, selects; } LoomCodeEdit;
typedef struct { size_t line, start, end; bool first; } LoomCodeRow;
typedef struct { size_t start, end; double x; } LoomCodePiece;
typedef struct { double x, y, width, height; } LoomCodeFrame;
typedef struct { size_t index, at, depth; uint8_t step; } LoomCodeBrackets;

typedef struct { int64_t width, height, columns, cellWidth, cellHeight; } LoomCodeSheet;
typedef struct { int64_t width, height; LoomCodeFrame label, picture; } LoomCodeCell;

int64_t loom_code_sheet_budget(void);
LoomCodeSheet loom_code_sheet(LoomCodeCell *_Nonnull initializedCells, size_t count);
LoomCodeFrame loom_code_sheet_label(LoomCodeSheet grid, intptr_t index);
LoomCodeFrame loom_code_sheet_flip(LoomCodeSheet grid, LoomCodeFrame frame);
bool loom_code_sheet_fits(double width, double height, double scale, int64_t used);

typedef struct {
    LoomCodeFrame stage, header, body, bodyBounds, preview;
    double corner, bodyCorner;
} LoomCodeStage;
typedef struct { double width, height; uint8_t style; bool sized; } LoomCodeDevice;

LoomCodeDevice loom_code_device(uint8_t preset);
LoomCodeStage loom_code_stage(double width, double height, uint8_t preset, double previewWidth, bool hasWidth, double zoom);
double loom_code_zoom(double value);
uint8_t loom_code_preset(double width, bool hasWidth, uint8_t current);
LoomCodeFrame loom_code_inspector_label(double width, double x, double y, double w, double h, double boundsWidth, double boundsHeight);
LoomCodeFrame loom_code_performance_label(double width, double boundsWidth, double boundsHeight);

uint32_t loom_code_colors(uint64_t limit, const uint8_t *_Nonnull input, size_t length, uint8_t *_Nonnull output, size_t count);
uint32_t loom_code_images(uint64_t limit, const uint8_t *_Nonnull input, size_t length, uint8_t *_Nonnull output, size_t count);
typedef struct { size_t lines, height, pixel_width, pixel_height; double scale_x, scale_y; } LoomCodeMapInfo;
typedef struct { LoomCodeFrame frame; uint8_t role; } LoomCodeMapBar;
typedef struct { size_t lines; double width, height, scale, content; } LoomCodeMapLayout;

typedef struct { uint32_t hex; double alpha; } LoomCodeColor;
typedef struct {
    LoomCodeColor chrome_background, sidebar_background, editor_background, gutter_background, canvas_background, surface, surface_strong;
    LoomCodeColor card, separator, accent, list_selection, list_selection_text, section_header, text;
    LoomCodeColor secondary, muted, current_line, bracket_fill, bracket_border, error, warning, success;
} LoomCodePalette;

LoomBridgeAnswer loom_code_literal(uint64_t limit, const uint8_t *_Nonnull input, size_t length);
LoomCodePalette loom_code_palette(bool dark);
LoomBridgeAnswer loom_code_chrome(bool dark);
LoomCodeColor loom_code_hex(const char *_Nonnull text, size_t length);
LoomBridgeAnswer loom_code_format_hex(double red, double green, double blue, double alpha);

typedef struct { size_t count, length; bool nonASCII; } LoomCodeLineInfo;
LoomCodeLineInfo loom_code_lines(const uint8_t *_Nonnull text, size_t length, size_t *_Nonnull starts, size_t count);
LoomCodeLineInfo loom_code_lines_edit(size_t *_Nonnull starts, size_t count, size_t oldLength, LoomCodeSpan range, const uint8_t *_Nonnull text, size_t length, size_t newLength);
size_t loom_code_lines_locate(const size_t *_Nonnull starts, size_t count, size_t length, size_t offset);
double loom_code_map_width(void);
LoomCodeMapInfo loom_code_map_info(const char *_Nonnull text, size_t length, double width);
size_t loom_code_map_rows(const char *_Nonnull text, size_t length, double width, LoomCodeMapBar *_Nonnull bars, size_t count);
LoomCodeMapLayout loom_code_map_layout(size_t lines, double width, double height);
LoomCodeFrame loom_code_map_diagnostic(LoomCodeMapLayout layout, size_t line);
LoomCodeFrame loom_code_map_slider(LoomCodeMapLayout layout, double height, LoomCodeFrame visible);
double loom_code_map_offset(LoomCodeMapLayout layout, double y, double height, double visible);

LoomBridgeAnswer loom_code_copy(uint64_t id);

LoomBridgeAnswer loom_code_buffer_new(uint8_t syntax, const uint8_t *_Nonnull text, size_t length);
LoomCodeState loom_code_buffer_act(uint64_t id, uint8_t action, intptr_t first, intptr_t second, bool extending, const uint8_t *_Nonnull text, size_t length);
LoomBridgeAnswer loom_code_buffer_text(uint64_t id, size_t start, size_t length);
LoomCodeChange loom_code_buffer_change(uint64_t id);
LoomCodeSpan loom_code_buffer_characters(uint64_t id);
LoomCodeSpan loom_code_buffer_unit(uint64_t id, size_t clicks, intptr_t offset);
LoomCodeSpan loom_code_buffer_content(uint64_t id, intptr_t offset);
size_t loom_code_buffer_line(uint64_t id, intptr_t offset);
size_t loom_code_buffer_line_start(uint64_t id, intptr_t line);
LoomCodeBrackets loom_code_buffer_brackets(uint64_t id, LoomCodeBrackets search, bool ignored);

LoomCodeEdit loom_code_typing(uint8_t syntax, uint8_t action, const uint16_t *_Nonnull text, size_t count, intptr_t location, intptr_t length,
                              const uint8_t *_Nonnull typed, size_t size);
LoomCodeBrackets loom_code_typing_brackets(const uint16_t *_Nonnull text, size_t count, intptr_t caret, LoomCodeBrackets search, bool ignored);
intptr_t loom_code_snippet_caret(const uint8_t *_Nonnull snippet, size_t length);

LoomBridgeAnswer loom_code_layout_new(uint64_t buffer, double width, double advance);
size_t loom_code_layout_replace(uint64_t id, uint64_t buffer, LoomCodeChange change);
LoomCodeRow loom_code_layout_row(uint64_t id, size_t row);
size_t loom_code_layout_row_at(uint64_t id, intptr_t offset, intptr_t line);
double loom_code_layout_x(uint64_t id, intptr_t offset, size_t row);
size_t loom_code_layout_offset(uint64_t id, size_t row, double x);
intptr_t loom_code_layout_character(uint64_t id, double x, double y);
size_t loom_code_layout_pieces(uint64_t id, size_t row, LoomCodePiece *_Nonnull pieces, size_t count);
size_t loom_code_layout_frames(uint64_t id, intptr_t location, intptr_t length, size_t first, size_t last, bool breaks, LoomCodeFrame *_Nonnull frames, size_t count);
size_t loom_code_layout_string(uint64_t id, size_t start, size_t end, uint8_t *_Nonnull text, size_t length);

LoomBridgeAnswer loom_code_matches_new(uint64_t buffer, const uint8_t *_Nonnull query, size_t length);
size_t loom_code_matches_replace(uint64_t id, uint64_t buffer, LoomCodeChange change);
size_t loom_code_matches_ranges(uint64_t id, LoomCodeSpan *_Nonnull ranges, size_t count);

#endif
