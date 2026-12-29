#ifndef LOOM_SEARCH_FIELD_H
#define LOOM_SEARCH_FIELD_H
#include "loom_scroll.h"

typedef struct { bool focused, text, tokens, loading, hidden, bare; } LoomSearchFlags;
typedef struct { bool empty, text, spinner, clear, clears; } LoomSearchVisibility;
typedef struct { bool atStart, blank, newline, accepted; } LoomSearchReplacement;
typedef struct { bool replaces, closes; } LoomSearchChanges;
typedef struct { size_t start, length; } LoomSearchSpan;
typedef struct { size_t location, length, head; intptr_t anchor, moving; } LoomSearchMove;
typedef struct {
    double width, height, promptWidth, promptHeight, iconWidth, iconHeight, clearWidth, clearHeight, tokens, leading, trailing;
    bool left, bare;
} LoomSearchMetrics;
typedef struct { double target, from, start, offset; bool known, focused; } LoomSearchSlide;
typedef struct { double ax, ay, bx, by, x, y; uint8_t verb; } LoomSearchStep;
typedef struct { LoomControlRect holder, icon, prompt, input, spinner; double inset; } LoomSearchFrames;

LoomSearchSpan loom_search_trim(const uint8_t *text, size_t count, bool single, bool focused);
LoomSearchReplacement loom_search_replacement(const uint8_t *text, size_t count, bool present, size_t start, size_t length, bool empty);
LoomSearchChanges loom_search_changes(bool matches, bool empty, bool focused, bool responder);
uint8_t loom_search_step(const uint8_t *text, size_t count);
LoomSearchMove loom_search_move(size_t start, size_t length, intptr_t anchor, bool forward, bool extending, intptr_t neighbor);
LoomSearchVisibility loom_search_visibility(LoomSearchFlags flags);
uint8_t loom_search_action(LoomSearchFlags flags, const uint8_t *event, size_t count, bool responder);
bool loom_search_press(LoomSearchFlags flags, double x, double y, LoomSearchMetrics metrics, double scale);
uint8_t loom_search_release(LoomSearchFlags flags, double x, double y, bool pressed, bool responder, LoomSearchMetrics metrics, double scale);
LoomSearchFrames loom_search_frames(LoomSearchMetrics metrics);
LoomControlRect loom_search_clear(LoomSearchMetrics metrics, double scale, bool zone);
LoomSearchSlide loom_search_slide(LoomSearchSlide slide, double x, bool focused, bool still, double time);
LoomSearchStep loom_search_outline(bool solid, size_t index);
#endif
