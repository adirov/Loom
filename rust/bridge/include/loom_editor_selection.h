#ifndef LOOM_EDITOR_SELECTION_H
#define LOOM_EDITOR_SELECTION_H

#include "loom_bridge.h"

#define LOOM_MOTION_CHARACTER 1u
#define LOOM_MOTION_VERTICAL 2u
#define LOOM_MOTION_WORD 3u
#define LOOM_MOTION_LINE 4u
#define LOOM_MOTION_PARAGRAPH 5u
#define LOOM_MOTION_PARAGRAPH_STEP 6u
#define LOOM_MOTION_PARAGRAPH_FORWARD 7u
#define LOOM_MOTION_DOCUMENT 8u

typedef struct { uint32_t kind; bool forward, visual, page, extending; } LoomEditorMotion;
typedef struct { size_t origin; bool forward, collapse; } LoomEditorDirection;
typedef struct { size_t index; bool upstream; } LoomEditorCaret;
typedef struct { double x, y; } LoomEditorGoal;

LoomEditorMotion loom_editor_motion(const char *_Nonnull selector, size_t length);
LoomEditorDirection loom_editor_direction(size_t anchor, size_t head, bool positive, bool rtl, bool extending);
LoomEditorCaret loom_editor_line_end(size_t limit, size_t trailing, size_t length);
LoomEditorGoal loom_editor_vertical(double x, double y, double height, bool has_goal, double goal_x, double goal_y,
                                    bool down, bool page, double used_height, double visible_height, double line_height);

#endif
