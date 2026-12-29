#ifndef LOOM_CHARTS_H
#define LOOM_CHARTS_H

#include "loom_bridge.h"

typedef struct { size_t first, end; } LoomChartRun;
typedef struct { double x, y; } LoomChartPoint;
typedef struct { double width, height, scale, lower, upper, bottom, top, right_bottom, right_top; size_t hovered; uint32_t kind; bool highlights, preview; } LoomChartFrame;
typedef struct { double width, inset, step, lower, upper; uint32_t kind; bool daily; } LoomChartAxis;
typedef struct { double start, step; size_t count, intervals, fraction_digits; } LoomChartScale;
typedef struct { size_t series; double sum, fraction, start, end; int64_t percent; } LoomChartSlice;
typedef struct { double x, y, radius, reach; } LoomChartCircle;
typedef struct { LoomChartPoint center, label; double size; } LoomChartSlicePlace;
typedef struct { double value, place, shown; uint32_t suffix; } LoomChartValueTick;
typedef struct { double start, step, lower, upper, rate; size_t fraction_digits; uint32_t unit; bool converts; } LoomChartValueAxis;
typedef struct { size_t count, fraction_digits; } LoomChartValueTicks;
typedef struct { double lower, upper; bool known; } LoomChartSpan;
typedef struct { double x, left, width, lower, upper; size_t pages; bool snaps; } LoomChartStrip;
typedef struct { uint32_t grip; double lower, upper, anchor; } LoomChartDrag;
typedef struct { LoomChartDrag drag; LoomChartSpan range; bool known; } LoomChartPress;
typedef struct { int64_t value, target; double time; int64_t landed; } LoomPieCount;
typedef struct { double width, height, stroke; } LoomPieFrame;
typedef struct { double total; size_t count; } LoomPieTotal;
typedef struct { double size, x, y; } LoomPieLabel;

LoomBridgeAnswer loom_charts_series(const double *_Nonnull values, size_t count);
LoomBridgeAnswer loom_charts_data(const double *_Nonnull x, size_t count, const uint64_t *_Nonnull series, size_t series_count);
size_t loom_charts_runs(const double *_Nonnull x, size_t length, size_t first, size_t end, double lower, double upper, size_t columns, LoomChartRun *_Nonnull runs, size_t capacity);
size_t loom_charts_samples(const double *_Nonnull y, size_t length, const LoomChartRun *_Nonnull runs, size_t count, bool endpoints, size_t *_Nonnull samples, size_t capacity);
uint32_t loom_charts_limits(uint64_t data, uint32_t kind, size_t first, size_t end, bool dual_axis, const double *_Nonnull weights, size_t count, double *_Nonnull limits, size_t length);
LoomBridgeAnswer loom_charts_layout(void);
uint32_t loom_charts_plot(uint64_t layout, uint64_t data, LoomChartFrame frame, const double *_Nonnull weights, size_t count, void *_Nonnull output, size_t length);
LoomChartPoint loom_charts_next(uint64_t layout, const double *_Nonnull weights, size_t count, void *_Nonnull output, size_t length);
uint32_t loom_charts_buckets(uint64_t data, size_t first, size_t end, size_t buckets, double step, const double *_Nonnull weights, size_t count, double *_Nonnull numbers, size_t length);
uint32_t loom_charts_bands(uint64_t data, size_t first, size_t end, size_t buckets, bool normalized, const double *_Nonnull weights, size_t count, double *_Nonnull bands, size_t length);
uint32_t loom_charts_spreads(uint64_t series, size_t first, size_t end, size_t size, LoomChartPoint *_Nonnull spreads, size_t length);
LoomChartRun loom_charts_window(const double *_Nonnull x, size_t length, double lower, double upper, double leading, size_t bleed);
LoomChartRun loom_charts_scale_window(const double *_Nonnull x, size_t length, double lower, double upper, double leading);
typedef struct { size_t left, right, intervals; } LoomAxisCounts;
LoomAxisCounts loom_charts_align(size_t left, size_t right, bool show_left, bool show_right);
size_t loom_charts_number(uint8_t kind, double value, double rate, uint8_t *_Nonnull out, size_t length);
LoomChartScale loom_charts_scale(double lower, double upper, double height, bool percent);
size_t loom_charts_ticks(const double *_Nonnull x, size_t length, LoomChartAxis axis, size_t *_Nonnull ticks, size_t capacity);
LoomChartPoint loom_charts_hit(const double *_Nonnull x, size_t length, double lower, double upper, double position, double step, bool midpoint, double leading);
size_t loom_charts_slices(uint64_t data, double lower, double upper, size_t selected, const double *_Nonnull weights, size_t count, LoomChartSlice *_Nonnull slices, size_t capacity);
LoomChartRun loom_charts_slice_window(int64_t index, size_t count);
size_t loom_charts_slice_hit(LoomChartPoint point, LoomChartPoint center, double radius, const LoomChartPoint *_Nonnull angles, size_t count);
LoomChartSlicePlace loom_charts_slice_place(LoomChartCircle circle, double start, double end, double fraction, size_t count, double raised);
LoomChartValueTicks loom_charts_value_ticks(LoomChartValueAxis axis, LoomChartValueTick *_Nonnull ticks, size_t capacity);
uint32_t loom_charts_x_format(const double *_Nonnull x, size_t length, uint32_t format, double step);
LoomChartSpan loom_charts_range_title(const double *_Nonnull x, size_t length, double lower, double upper, uint32_t format, double step, uint32_t kind, bool dual_axis);
LoomChartPoint loom_charts_range(double lower, double upper, double least);
LoomChartPoint loom_charts_page(int64_t index, size_t count);
size_t loom_charts_page_at(double center, size_t count);
uint32_t loom_charts_strip_hit(LoomChartStrip strip, bool paged);
LoomChartPress loom_charts_strip_press(LoomChartStrip strip, size_t clicks, bool paged);
LoomChartSpan loom_charts_strip_drag(LoomChartStrip strip, LoomChartDrag drag, double least);
uint32_t loom_charts_pie_counts(LoomPieCount *_Nonnull counts, size_t count, int64_t steps);
size_t loom_charts_pie_hover(const double *_Nonnull selection, const double *_Nonnull shrinks, size_t count, size_t selected, double step, double *_Nonnull frames, size_t length);
LoomPieTotal loom_charts_pie_sectors(LoomPieFrame frame, void *_Nonnull sectors, size_t count);
size_t loom_charts_pie_hit(LoomPieFrame frame, double x, double y, const void *_Nonnull sectors, size_t count);
LoomChartPoint loom_charts_pie_tooltip(LoomPieFrame frame, double middle);
LoomPieLabel loom_charts_pie_label(double middle, double radius);
uint32_t loom_charts_pie_lives(void *_Nonnull lives, size_t count);

#endif
