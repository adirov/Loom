#ifndef LOOM_SPLIT_H
#define LOOM_SPLIT_H
#include "loom_scroll.h"

#define LOOM_SPLIT_DONE 0u
#define LOOM_SPLIT_NOTICE 1u
#define LOOM_SPLIT_LAYOUT 2u
#define LOOM_SPLIT_MOVE 3u
#define LOOM_SPLIT_SHIFT 4u
#define LOOM_SPLIT_RUN 5u
#define LOOM_SPLIT_REST 6u
#define LOOM_SPLIT_BEGIN_RESIZE 7u
#define LOOM_SPLIT_END_RESIZE 8u
#define LOOM_SPLIT_OWN 9u
#define LOOM_SPLIT_WILL_APPEAR 10u
#define LOOM_SPLIT_DID_APPEAR 11u
#define LOOM_SPLIT_WILL_DISAPPEAR 12u
#define LOOM_SPLIT_DID_DISAPPEAR 13u
#define LOOM_SPLIT_REMOVE 14u
#define LOOM_SPLIT_RAISE 15u
#define LOOM_SPLIT_RESUME 16u

typedef struct { uint64_t pane; uint32_t kind; bool animated, leaves, silent; } LoomSplitStep;
typedef struct { double width, height, now; bool folds, changes, hides_list, list_trails, right_to_left, resizes, reduces_motion, has_window, is_shown, awaits_layout; } LoomSplitHost;
typedef struct { double top, leading, bottom, trailing; bool is_live; } LoomSplitInsets;
typedef struct { LoomControlRect frame; double leading, trailing; bool has_slot; } LoomSplitPlace;
typedef struct { uint64_t pane; double width, content_minimum; bool animated, floats, is_pop; } LoomSplitRequest;
typedef struct { bool is_covered, has_current, sees_current, has_requested; } LoomSplitDocked;
typedef struct { double x, y; bool is_held, resizes; } LoomSplitDragged;
typedef struct { LoomControlRect handle; double backdrop, dim; bool changed, has_handle, has_backdrop, docks; } LoomSplitDrawing;
typedef struct {
    LoomControlRect handle, slot, backdrop;
    double fixed_width, reserved, corner;
    size_t fixed_count;
    uint64_t pane, current, docked;
    int64_t mode;
    bool is_automatic, is_folding, is_animating, has_handle, has_content, has_slot, has_backdrop, reserves, is_suspended, overlays, list_on_right;
} LoomSplitPlan;

LoomBridgeAnswer loom_split_new(void);
LoomSplitStep loom_split_next(uint64_t id);
LoomSplitPlan loom_split_plan(uint64_t id);
uint64_t loom_split_name(uint64_t id);
void loom_split_host(uint64_t id, LoomSplitHost host);
void loom_split_tokens(uint64_t id);
void loom_split_token(uint64_t id, const uint8_t *_Nonnull name, size_t length, double value);
void loom_split_mode(uint64_t id, int64_t mode);
void loom_split_range(uint64_t id, int64_t mode, double min, double max);
uint64_t loom_split_insert(uint64_t id, intptr_t index, double min, double max, LoomControlRect frame);
void loom_split_remove(uint64_t id, uint64_t pane);
void loom_split_lose(uint64_t id, uint64_t pane);
void loom_split_proportion(uint64_t id, uint64_t pane, double min, double max);
void loom_split_fixed(uint64_t id, uint64_t pane, bool fixed);
void loom_split_accessory(uint64_t id, uint64_t pane, bool trails, double width, double collapsed);
void loom_split_fold(uint64_t id);
void loom_split_follow_width(uint64_t id);
void loom_split_follow_panes(uint64_t id);
void loom_split_arrange(uint64_t id, const LoomSplitInsets *_Nonnull insets, size_t count);
LoomSplitPlace loom_split_place(uint64_t id, size_t index);
LoomSplitDrawing loom_split_draw(uint64_t id);
void loom_split_slide(uint64_t id, bool animated, bool folds);
void loom_split_begin_slide(uint64_t id);
void loom_split_step(uint64_t id);
LoomSplitDragged loom_split_drag(uint64_t id, bool begins, double x, double y, double dx, double dy, bool allowed);
int8_t loom_split_folds_at(uint64_t id, double x);
bool loom_split_release(uint64_t id);
LoomSplitDragged loom_split_resize_point(uint64_t id, double x, double y);
bool loom_split_can_show(uint64_t id, double width, double minimum);
void loom_split_request(uint64_t id, LoomSplitRequest request, LoomSplitDocked docked);
LoomSplitRequest loom_split_queued(uint64_t id);
bool loom_split_holds(uint64_t id, uint64_t pane);
LoomControlRect loom_split_dock(uint64_t id, double width, double height, double top, LoomSplitInsets insets, bool is_split);
bool loom_split_undock(uint64_t id);
void loom_split_replace(uint64_t id);
double loom_split_shift(uint64_t id, uint64_t pane, double width);

#endif
