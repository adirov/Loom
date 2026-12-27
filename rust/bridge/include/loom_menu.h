#ifndef LOOM_MENU_H
#define LOOM_MENU_H
#include "loom_scroll.h"

typedef struct {
    bool hover, consumeOutside, blocksParent, windowKeyboard, inMenu, sidePanel, parentEvent, routed, expanded, inExpanded, top;
} LoomMenuContext;
typedef struct { uint32_t action; bool swallow, interacted, consumeToken; } LoomMenuRoute;
typedef struct { intptr_t highlighted, opening; bool clear, leave; } LoomMenuMove;
typedef struct { double width, height; bool scrolls; } LoomMenuDimensions;
typedef struct { uint64_t state; double time; intptr_t selected, hovered, parent; bool submenus, rtl, command, repeated, shortcut, enter; } LoomMenuKey;
typedef struct { LoomBridgeAnswer state; intptr_t row; uint8_t code; } LoomMenuAction;
LoomMenuAction loom_menu_press(LoomMenuKey key, const uint8_t *_Nonnull text, size_t size, const uint32_t *_Nonnull lengths, size_t count);
LoomMenuRoute loom_menu_route(uint32_t event, LoomMenuContext context, bool interacted);
bool loom_menu_handoff(bool blocks, bool expanded, bool inside, bool parent, uint32_t event);
uint32_t loom_menu_monitor(bool same, bool drag, bool up);
uint32_t loom_menu_activate(uint8_t flags, bool mouse);
intptr_t loom_menu_arm(uint8_t flags, intptr_t row, intptr_t current, bool handles);
LoomMenuMove loom_menu_move(uint8_t hoverFlags, uint8_t highlightFlags, intptr_t hovered, intptr_t highlighted, intptr_t selected, intptr_t child);
intptr_t loom_menu_step(const uint8_t *_Nonnull rows, size_t count, intptr_t selected, bool forward, bool wrap);
LoomMenuDimensions loom_menu_size(double width, double height, double minWidth, double maxHeight, double screenWidth, double screenHeight, const double *_Nonnull limits, size_t count);
bool loom_popover_present(bool parent, bool descendant, bool superview, bool anchor, double width, double height);
LoomControlRect loom_popover_clip(LoomControlRect rect, LoomControlRect bounds);
double loom_menu_fit(double at, double length, double limit, double margin);
LoomControlRect loom_menu_root(LoomControlRect trigger, LoomControlRect button, LoomControlRect size, bool bottom, bool rtl);
LoomControlRect loom_menu_submenu(LoomControlRect item, LoomControlRect item_size, LoomControlRect size, bool rtl);
LoomControlRect loom_menu_adjust(LoomControlRect rect, LoomControlRect visible, bool full, LoomControlRect parent, bool rtl);
LoomControlRect loom_menu_anchor(LoomControlRect rect, LoomControlRect cursor, LoomControlRect button);
LoomControlRect loom_menu_child_anchor(LoomControlRect rect, LoomControlRect item, LoomControlRect panel);
LoomControlRect loom_menu_panel(LoomControlRect menu, LoomControlRect size, double extra, bool outer);
LoomControlRect loom_menu_panel_anchor(LoomControlRect menu, LoomControlRect frame, LoomControlRect cursor);
LoomControlRect loom_menu_origin(LoomControlRect anchor, LoomControlRect bounds, LoomControlRect position, bool flipped);
LoomControlRect loom_menu_resize(LoomControlRect frame, LoomControlRect size);
LoomControlRect loom_menu_constrain(LoomControlRect rect, LoomControlRect visible, bool top);
typedef struct { uint64_t id, title, source; uint8_t flags; } LoomMenuIdentity;
typedef struct { intptr_t dismiss, child, selected, gainedSelected, gainedHovered; bool clearSelection, clearHover; } LoomMenuChanges;
LoomMenuChanges loom_menu_changes(const LoomMenuIdentity *_Nonnull entries, size_t count, const LoomMenuIdentity *_Nonnull previous, size_t oldCount, size_t level, intptr_t child, intptr_t selected, intptr_t hovered);
bool loom_menu_loaded(intptr_t row, uint8_t flags, bool nonempty, bool sameSource, bool hasSource, bool sameTitle);
uint8_t loom_menu_focus(intptr_t row, intptr_t revision, intptr_t now, intptr_t hovered, intptr_t selected);
intptr_t loom_menu_dismiss(intptr_t level, intptr_t count, intptr_t selected, intptr_t row);
size_t loom_menu_path(int64_t *_Nonnull levels, size_t count, intptr_t row);
double loom_menu_width(double screen, double minimum);

typedef struct { double fraction, scale, opacity, radius; } LoomBubbleFrame;
typedef struct { double fraction; LoomControlRect rect; double opacity; } LoomMenuRevealFrame;
double loom_bubble_duration(void);
size_t loom_menu_frames(double seconds, size_t count);
double loom_bubble_open(size_t index, size_t count);
double loom_bubble_opacity(double open);
double loom_bubble_pill(double radius, double width, double height);
LoomBubbleFrame loom_bubble_key(double open, double fraction, double scale, double pill, double radius);
LoomBubbleFrame loom_bubble_frame(double time, double scale, double radius, double width, double height);
double loom_bubble_fade(double time);
double loom_menu_unfold(double fraction, double share);
LoomMenuRevealFrame loom_menu_reveal(size_t index, size_t count, LoomControlRect shape, bool leading, bool upper, bool custom, LoomControlRect sample);
LoomControlRect loom_menu_fade(double y, bool upper, double band);
bool loom_menu_owner(bool inside, bool full);
uint8_t loom_menu_direction(double x, double y, LoomControlRect shape);
typedef struct { intptr_t hovered, highlighted; bool stop; } LoomHitRow;
LoomHitRow loom_menu_row(intptr_t index, LoomControlRect rect, double x, double y, bool highlight, intptr_t hovered, intptr_t highlighted);
bool loom_menu_selectable(bool separator, bool inert);
bool loom_menu_has_submenu(bool empty, bool loader);
bool loom_menu_opens(bool children, bool same, bool source, bool title);
intptr_t loom_menu_match(const uint8_t *_Nonnull rows, size_t count, uint8_t kind, intptr_t selected, bool repeated, bool plain);
#endif
