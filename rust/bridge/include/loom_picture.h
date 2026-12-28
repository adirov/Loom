#ifndef LOOM_PICTURE_H
#define LOOM_PICTURE_H
#include "loom_bridge.h"

LoomBridgeAnswer loom_picture_quote(size_t width, size_t height, double w, double h, double radius, double line, double title, uint32_t fill, uint32_t header, uint32_t tint, uint64_t secondary, uint64_t tertiary);
LoomBridgeAnswer loom_picture_quote_slice(size_t width, size_t height, double w, double h, double radius, double line, double title, uint32_t fill, uint32_t header, uint32_t tint, uint64_t secondary, uint64_t tertiary, double x, double y, double wide, double tall);
LoomBridgeAnswer loom_picture_vector(size_t width, size_t height, uint32_t current, uint64_t tint, const uint8_t *_Nonnull vector, size_t length);
LoomBridgeAnswer loom_picture_bgra(size_t width, size_t height, size_t stride, const uint8_t *_Nonnull pixels, size_t length);
LoomBridgeAnswer loom_picture_draw(size_t width, size_t height, bool opaque, const double *_Nullable program, size_t count, const uint64_t *_Nullable images, size_t image_count);
typedef struct { size_t width, height, stride; } LoomPictureRows;
bool loom_picture_draw_into(LoomPictureRows rows, bool opaque, const double *_Nullable program, size_t count, const uint64_t *_Nullable images, size_t image_count, uint8_t *_Nonnull output, size_t length);
bool loom_picture_draw_one(LoomPictureRows rows, bool opaque, const double *_Nullable program, size_t count, LoomPictureRows source, const uint8_t *_Nonnull pixels, size_t pixel_count, uint8_t *_Nonnull output, size_t length);
typedef struct { size_t first_column, end_column, first_row, end_row; bool crisp; } LoomPictureClip;
LoomBridgeAnswer loom_picture_paint(uint64_t id, bool opaque, LoomPictureClip clip, const float *_Nullable mask, size_t mask_count, const double *_Nullable program, size_t count, const uint64_t *_Nullable images, size_t image_count);
bool loom_picture_coverage(size_t width, size_t height, bool even_odd, const double *_Nullable program, size_t count, float *_Nonnull output, size_t length);
bool loom_picture_read(uint64_t id, uint8_t *_Nonnull output, size_t length);

typedef struct { double x, y, width, height; } LoomPictureRect;
typedef struct { double a, b, c, d, tx, ty; } LoomPictureTransform;
typedef struct { LoomPictureRect frame; double radius; uint32_t bits; } LoomPictureCorners;
enum { LOOM_PICTURE_NEAREST = 1, LOOM_PICTURE_TINT = 2, LOOM_PICTURE_CLIP = 4 };
typedef struct { float blue, green, red, alpha; } LoomPicturePixel;
enum { LOOM_PICTURE_PUSH, LOOM_PICTURE_OVER, LOOM_PICTURE_KEEP_ALPHA, LOOM_PICTURE_CROSS };

LoomBridgeAnswer loom_picture_layer_open(LoomPictureRect frame);
bool loom_picture_layer_image(uint64_t layer, uint64_t image, LoomPictureRect frame, LoomPictureTransform transform, uint32_t flags, uint32_t tint_rgba, LoomPictureCorners clip);
bool loom_picture_layer_image_color(uint64_t layer, uint64_t image, LoomPictureRect frame, LoomPictureTransform transform, uint32_t flags, LoomPicturePixel premultiplied_tint, LoomPictureCorners clip);
bool loom_picture_layer_fill(uint64_t layer, LoomPictureTransform transform, LoomPictureCorners outer, bool has_hole, LoomPictureCorners inner, LoomPicturePixel premultiplied_color);
typedef struct { uint32_t kind; double start_x, start_y, end_x, end_y; } LoomPictureGradient;
typedef struct { LoomPicturePixel fill, stroke; double width, miter, start, end; uint32_t cap, join; bool even_odd; } LoomPicturePathStyle;
bool loom_picture_layer_gradient(uint64_t layer, LoomPictureTransform transform, LoomPictureCorners clip, LoomPictureGradient line, const float *_Nullable bgra, size_t components, const double *_Nullable places, size_t stops);
bool loom_picture_layer_path(uint64_t layer, LoomPictureTransform transform, LoomPicturePathStyle style, const double *_Nullable elements, size_t count);
bool loom_picture_layer_corners(uint64_t layer, LoomPictureTransform transform, LoomPictureCorners clip);
bool loom_picture_layer_group(uint64_t layer, uint32_t operation, float opacity);
LoomBridgeAnswer loom_picture_layer_bitmap(uint64_t layer);
LoomBridgeAnswer loom_picture_layer_copy(uint64_t layer);
bool loom_picture_layer_mask(uint64_t layer, const double *_Nonnull runs, size_t count);
bool loom_picture_layer_keep_round(uint64_t layer, LoomPictureTransform inverse, double unit, LoomPictureCorners clip);
uint32_t loom_picture_layer_read(uint64_t layer, uint8_t *_Nonnull out, size_t length);
bool loom_picture_layer_clear(uint64_t layer);
enum { LOOM_PICTURE_REPLACE = 4 };
bool loom_picture_layer_combine(uint64_t layer, uint64_t other, uint32_t operation, float opacity, LoomPictureRect rect);
enum { LOOM_INK_SAVE, LOOM_INK_RESTORE, LOOM_INK_CLIP, LOOM_INK_FILL, LOOM_INK_STROKE };
bool loom_picture_layer_ink_state(uint64_t layer, uint32_t operation, LoomPictureRect rect, LoomPicturePixel color);
LoomPictureRect loom_picture_layer_ink_bounds(uint64_t layer);
bool loom_picture_layer_ink_path(uint64_t layer, uint32_t operation, LoomPictureTransform transform, LoomPicturePathStyle style,
                                 const double *_Nullable elements, size_t count, const double *_Nullable dash, size_t length);
enum { LOOM_INK_MASK, LOOM_INK_COMPOSITE, LOOM_INK_IMAGE };
bool loom_picture_layer_pixels(uint64_t layer, LoomPictureRows rows, const uint8_t *_Nonnull pixels, size_t length, LoomPictureRect frame,
                               LoomPictureTransform transform, uint32_t flags, LoomPicturePixel tint, LoomPictureCorners clip);
bool loom_picture_layer_ink_image(uint64_t layer, LoomPictureRows rows, const uint8_t *_Nonnull pixels, size_t length,
                                 uint32_t operation, LoomPictureRect bounds, LoomPictureRect frame,
                                  LoomPictureTransform inverse, double unit);
uint32_t loom_picture_layer_coverage(LoomPictureRect rect, bool even_odd, const double *_Nonnull points, size_t count, float *_Nonnull out, size_t length);
#endif
