#ifndef LOOM_ACCESS_H
#define LOOM_ACCESS_H
#include "loom_scroll.h"
LoomBridgeAnswer loom_access_trim(const uint8_t *_Nonnull text, size_t length, bool chevrons);
bool loom_access_single_link(const uint8_t *_Nonnull text, size_t length, intptr_t start, intptr_t count);
bool loom_access_chevron(uint32_t point);
uint8_t loom_access_flags(const uint8_t *_Nonnull name, size_t length);
uint8_t loom_access_shown_frame(bool clipped, bool offscreen, bool trusted, bool visible);
bool loom_access_allowed(bool disabled, bool hidden, bool handler, bool offered);
bool loom_access_slider(uint8_t kind, bool disabled, bool interactive);
intptr_t loom_access_index(double index, size_t length);

typedef struct { bool press, adjust, edit; } LoomAccessActions;
typedef struct { bool adjust, tap, press, labelled, checkmark; } LoomAccessTraits;
uint8_t loom_access_named(const uint8_t *_Nonnull name, size_t length);
uint8_t loom_access_role(uint8_t kind, LoomAccessTraits traits);
uint8_t loom_access_text(bool actions, bool parentPress, bool press, bool links, bool single);
LoomAccessActions loom_access_actions(uint8_t kind, bool disabled, bool interactive, bool slider, bool press, bool link, bool adjust);
uint8_t loom_access_part(uint8_t kind, bool hidden, bool sensitive, bool reads, bool owns, bool native, bool scroll, bool pager);
double loom_access_distance(double start, double end, double low, double high);
typedef struct { LoomControlRect bounds; double shown; uint32_t slide; } LoomSpokenSurface;
typedef struct { uint64_t page, identity, revision; uint32_t instance; bool focused, linked, sensitive; } LoomSpokenItem;
typedef struct { uint8_t press, adjust; bool menu, focus, reveal; int8_t selected; bool changes, unclipped; double value; } LoomSpokenRights;
typedef struct { LoomControlRect frame; bool present, selected, press, menu; } LoomSpokenSegment;
LoomSpokenSegment loom_access_segment(LoomSpokenItem item, size_t index, const uint8_t *_Nonnull text, size_t count);
LoomSpokenRights loom_access_rights(LoomSpokenItem item, int32_t direction);
LoomBridgeAnswer loom_access_tree(uint64_t id, bool sensitive, LoomSpokenSurface surface, double x, double y);
LoomBridgeAnswer loom_access_chart(LoomSpokenItem item, uint32_t index);
LoomBridgeAnswer loom_access_commands(LoomSpokenItem item);
LoomControlRect loom_access_bounds(LoomSpokenItem item, LoomSpokenSurface surface, bool clipped);
uint8_t loom_access_press(bool disabled, bool text, bool link, bool handler, bool single, bool field, bool toggle);
#endif
