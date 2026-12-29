#ifndef LOOM_TIME_PICKER_H
#define LOOM_TIME_PICKER_H
#include "loom_bridge.h"

typedef struct { int64_t hours, minutes, seconds; bool hasSeconds; } LoomClockFields;
typedef struct { LoomClockFields time; intptr_t focused; bool replaces, accepted, advances; } LoomPickerEdit;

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
