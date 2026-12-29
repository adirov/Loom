#ifndef LOOM_SELECTION_GEOMETRY_H
#define LOOM_SELECTION_GEOMETRY_H
#include "loom_scroll.h"

typedef struct { LoomControlRect line; double dx, dy; bool continues, rtl; } LoomEditorBand;
typedef struct { LoomControlRect first, second; bool paired; } LoomEditorPair;

LoomEditorPair loom_editor_band(LoomEditorBand band, LoomControlRect bounds);
size_t loom_editor_parts(LoomEditorBand band, LoomControlRect *parts, size_t count);
LoomControlRect loom_editor_wrap_caret(LoomControlRect line, double width, double trailing);
LoomControlRect loom_editor_bidi_caret(LoomControlRect line, double width, double primary, double secondary, bool upstream);
LoomControlRect loom_editor_line_caret(LoomControlRect line, double width, double x, bool relative);
bool loom_editor_past_end(double y, double bottom, LoomControlRect empty);
size_t loom_editor_snap(size_t start, size_t length, double fraction);
bool loom_editor_upstream(double x, double y, double caretX, double caretY, double otherX, bool soft);
#endif
