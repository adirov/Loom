#ifndef LOOM_TOKENS_H
#define LOOM_TOKENS_H
#include "loom_scroll.h"

typedef struct { intptr_t index; uint8_t tag; bool handled; } LoomTokenAction;
typedef struct { double x, y, height; } LoomTokenPosition;
typedef struct { size_t added, removed; bool rearranged; } LoomTokenChanges;
typedef struct { double offset, content, width, height; } LoomTokenViewport;
typedef struct { size_t location, length; } LoomTokenRange;

LoomTokenAction loom_token_step(uint8_t key, bool enabled, size_t start, size_t length, intptr_t selected, size_t count, bool removes);
LoomTokenAction loom_token_after_removing(size_t index, size_t count);
LoomTokenPosition loom_token_advance(double x, double y, double item, double next, bool more, double width);
LoomTokenChanges loom_token_changes(const int64_t *old, size_t before, const int64_t *list, size_t after, bool same_prefix, int64_t *output, size_t capacity);
size_t loom_token_removed(const int64_t *old, size_t before, const int64_t *list, size_t after, int64_t *output, size_t capacity);
uint8_t loom_token_text(bool changed, bool matches);

bool loom_token_forward(intptr_t previous, size_t start);
LoomTokenRange loom_token_character(bool forward, size_t start, size_t length, bool focused, size_t count);
double loom_token_line(double text, double width, double padding);
double loom_token_offset(LoomControlRect character, double padding, double from, double width, double line);
uint8_t loom_token_ink(bool selected, bool failed);
double loom_token_lighter(double component);

bool loom_token_focuses(bool hit, bool enabled, bool placeholder);
uint8_t loom_token_click(bool same, bool down, bool up);
double loom_token_limit(LoomTokenViewport view);
bool loom_token_overflows(LoomTokenViewport view);
LoomControlRect loom_token_bounds(LoomTokenViewport view);
LoomControlRect loom_token_knob(LoomTokenViewport view);
double loom_token_move(LoomTokenViewport view, double y);
double loom_token_wheel(LoomTokenViewport view, double delta, bool precise);
LoomControlRect loom_token_host(LoomTokenViewport view, LoomControlRect rect, LoomControlRect frame);
LoomControlRect loom_token_visible(LoomTokenViewport view, LoomControlRect rect, LoomControlRect frame);
#endif
