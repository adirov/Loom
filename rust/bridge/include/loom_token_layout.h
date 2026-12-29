#ifndef LOOM_TOKEN_LAYOUT_H
#define LOOM_TOKEN_LAYOUT_H
#include "loom_scroll.h"

typedef struct { double width, x, y; } LoomTokenSlot;
typedef struct { uint8_t movement; bool fades, pops; } LoomTokenTransition;
typedef struct { double height; bool changed, first, animate, notify; } LoomTokenResize;
typedef struct { double width, height; LoomControlRect title, clear; } LoomTokenChip;
typedef struct { LoomControlRect frame; double x, y; } LoomTokenEditor;
typedef struct {
    double x, y, height;
    LoomTokenEditor editor;
    LoomTokenTransition fresh, kept;
    float opacity;
} LoomTokenLayout;

LoomTokenLayout loom_token_layout(LoomTokenSlot *slots, size_t count, double width, bool animated, bool reduced);
LoomTokenChip loom_token_chip(double width, double height, double clearWidth, double clearHeight, bool rasterized);
LoomTokenEditor loom_token_editor(double x, double y, double width);
LoomTokenTransition loom_token_transition(bool fresh, bool animated, bool reduced);
LoomTokenResize loom_token_resize(double content, double previous, bool first, bool animated);
#endif
