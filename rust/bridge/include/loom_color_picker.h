#ifndef LOOM_COLOR_PICKER_H
#define LOOM_COLOR_PICKER_H

#include "loom_scroll.h"
#include "loom_vectors.h"

typedef struct { double hue, saturation, brightness; } LoomPickerHSV;
typedef struct { LoomPickerHSV color; uint32_t shown, result; uint8_t part; } LoomPickerSelection;
typedef struct { LoomControlRect plane, bar; } LoomPickerLayout;
typedef struct { LoomVectorPoint points[2][3]; } LoomPickerTriangles;

typedef struct { uint8_t digits[7]; } LoomPickerHex;

LoomPickerHSV loom_picker_unpack(uint32_t rgb);
uint32_t loom_picker_pack(LoomPickerHSV color);
LoomPickerHex loom_picker_hex(uint32_t rgb);
LoomPickerSelection loom_picker_new(void);
LoomPickerSelection loom_picker_show(LoomPickerSelection state, uint32_t rgb);
LoomPickerSelection loom_picker_press(LoomPickerSelection state, double x, double y, double width, double height, bool has_pointer, LoomControlRect pointer);
LoomPickerSelection loom_picker_drag(LoomPickerSelection state, double x, double y, double width, double height);
LoomPickerSelection loom_picker_end(LoomPickerSelection state, bool cancel);
LoomPickerLayout loom_picker_layout(double width, double height);
LoomControlRect loom_picker_knob(LoomPickerLayout layout, LoomPickerHSV color);
LoomControlRect loom_picker_pointer(LoomPickerLayout layout, double brightness);
LoomPickerTriangles loom_picker_triangles(LoomControlRect frame);
bool loom_picker_on_bar(LoomPickerLayout layout, double x, double y, LoomControlRect pointer);
LoomPickerHSV loom_picker_pick(LoomPickerLayout layout, bool bar, double x, double y, LoomPickerHSV color);

#endif
