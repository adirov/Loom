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
#endif
