#ifndef LOOM_SHADER_H
#define LOOM_SHADER_H

#include "loom_bridge.h"

typedef struct { size_t columns, rows; double block; } LoomShaderGrid;
LoomShaderGrid loom_shader_grid(double width, double height, double block, size_t limit);
LoomShaderGrid loom_shader_scatter(double width, double height, double block, float requested, bool trusted);
bool loom_shader_valid_name(const char *_Nonnull name, size_t length);

typedef struct { float r, g, b, a; } LoomShaderColor;
typedef LoomShaderColor (*LoomShaderSample)(uint64_t, uint32_t, float, float, bool, float);
typedef struct { size_t start, width, count; } LoomShaderTile;
#define LOOM_SHADER_TILE_PIXELS 1024u

typedef struct {
    double x, y, width, height, advance, ascent, descent;
    size_t has_ink;
} LoomGlyphMeasure;
typedef struct {
    size_t source, x, y;
    double rect[4];
    float uv[4], size[2], offset[2];
} LoomGlyphCell;
typedef struct {
    size_t count, columns, cell_width, cell_height, width, height;
    double scale;
} LoomGlyphGrid;
LoomGlyphGrid loom_shader_glyph_plan(const LoomGlyphMeasure *_Nonnull input, size_t count, bool outlines,
                                    double scale, LoomGlyphCell *_Nonnull output, size_t capacity);

LoomBridgeAnswer loom_shader_program(const uint64_t *_Nonnull words, size_t count, uint8_t mode);
LoomBridgeAnswer loom_shader_fields(uint64_t program);
LoomBridgeAnswer loom_shader_source(uint64_t build, const uint8_t *_Nonnull input, size_t count);
LoomBridgeAnswer loom_shader_diagnostic(uint64_t file_length, const uint8_t *_Nonnull input, size_t count);
double loom_shader_work(uint64_t program);
LoomBridgeAnswer loom_shader_metal(uint64_t program, const uint8_t *_Nonnull name, size_t count);
LoomBridgeAnswer loom_shader_wgsl(uint64_t program);
LoomBridgeAnswer loom_shader_words(uint64_t program);
LoomBridgeAnswer loom_shader_machine(uint64_t program);
uint32_t loom_shader_info(uint64_t machine, uint64_t *_Nonnull output, size_t length);
uint32_t loom_shader_run(uint64_t machine, uint64_t changes, const void *_Nonnull slots, size_t count,
                         uint32_t mode, void *_Nonnull output, size_t length, LoomShaderSample _Nullable sample, uint64_t context);
uint32_t loom_shader_draw(uint64_t machine, uint64_t changes, const void *_Nonnull slots, size_t count,
                          size_t width, void *_Nonnull output, size_t length, double budget, LoomShaderSample _Nullable sample, uint64_t context);

LoomBridgeAnswer loom_shader_layer(size_t width, size_t height);
size_t loom_shader_allocated(uint64_t layer);
LoomShaderTile loom_shader_tiles(uint64_t layer, size_t index, void *_Nonnull output, size_t floats);
LoomBridgeAnswer loom_shader_coverage(size_t width, size_t height, float x, float y);
bool loom_shader_add(uint64_t coverage, uint64_t placer, size_t count, float time, const void *_Nonnull args, size_t length);
uint32_t loom_shader_sprites(uint64_t fragment, uint64_t placer, size_t count, size_t width, size_t height,
                             float x, float y, float time, const void *_Nonnull args, size_t length,
                             uint64_t layer, void *_Nullable output, size_t floats, LoomShaderSample _Nullable sample, uint64_t context);

typedef struct { size_t count; double boxes, covered; } LoomShaderWork;
LoomShaderWork loom_shader_workload(const float *_Nonnull packed, size_t length, size_t width, size_t height, float x, float y);
uint32_t loom_shader_bgra(const void *_Nonnull rgba, size_t count, bool covers, uint8_t *_Nonnull bytes, size_t length);
uint32_t loom_shader_records(uint64_t machine, float x, float y, size_t width,
                             const void *_Nonnull params, size_t count, const void *_Nonnull packed, size_t length,
                             const uint8_t *_Nonnull texture, size_t bytes, size_t columns, bool linear, bool allow_nonfinite_args,
                             void *_Nonnull output, size_t floats, LoomShaderSample _Nullable sample, uint64_t context);

#endif
