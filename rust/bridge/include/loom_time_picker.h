#ifndef LOOM_TIME_PICKER_H
#define LOOM_TIME_PICKER_H
#include "loom_scroll.h"
#include "loom_vectors.h"

typedef struct { double fontSize, weight, paddingX, paddingY, radius; } LoomTimeMetrics;
typedef struct { LoomControlRect first, second; } LoomTimeSeparators;
typedef struct { LoomControlRect hours, minutes, seconds; LoomTimeSeparators separators; } LoomTimeFrames;

LoomTimeMetrics loom_time_metrics(void);
LoomTimeFrames loom_time_frames(LoomVectorPoint size, LoomVectorPoint colon, LoomVectorPoint hours, LoomVectorPoint minutes, LoomVectorPoint seconds, bool hasSeconds);
bool loom_time_contains(LoomControlRect field, double x, double y);

typedef struct { int64_t hours, minutes, seconds; bool hasSeconds; } LoomClockFields;
typedef struct { LoomClockFields time; intptr_t focused; bool replaces, accepted, advances; } LoomPickerEdit;

typedef struct { LoomPickerEdit state; int8_t action; } LoomTimePress;
LoomTimePress loom_time_press(LoomPickerEdit state, uint16_t code, bool shift, bool busy, bool enabled);
LoomTimePress loom_time_press_name(LoomPickerEdit state, const uint8_t *_Nonnull name, size_t count, bool shift, bool busy, bool enabled);
LoomClockFields loom_time_setting(LoomClockFields time, intptr_t field, int64_t value);
intptr_t loom_time_limit(intptr_t field);
int8_t loom_time_key(uint16_t code, bool shift, bool busy, bool enabled);
int8_t loom_time_key_name(const uint8_t *_Nonnull name, size_t count, bool shift, bool busy, bool enabled);
LoomPickerEdit loom_time_begin(LoomPickerEdit state, intptr_t field, bool enabled);
LoomPickerEdit loom_time_end(LoomPickerEdit state);
LoomPickerEdit loom_time_select(LoomPickerEdit state, intptr_t field);
LoomPickerEdit loom_time_show(LoomPickerEdit state, LoomClockFields time);
LoomPickerEdit loom_time_apply(LoomPickerEdit state, LoomClockFields time);
intptr_t loom_time_neighbor(LoomPickerEdit state, bool right);
bool loom_time_tabs_out(LoomPickerEdit state, bool forward);
LoomPickerEdit loom_time_digit(LoomPickerEdit state, uint8_t digit, bool busy, bool enabled, bool commit);
LoomPickerEdit loom_time_adjust(LoomPickerEdit state, intptr_t field, bool up, bool busy, bool enabled, bool commit);
LoomPickerEdit loom_time_enter(LoomPickerEdit state, intptr_t field, double value, bool busy, bool enabled, bool commit);
#endif
