#ifndef LOOM_PAGE_H
#define LOOM_PAGE_H

#include "loom_bridge.h"

LoomBridgeAnswer loom_page_fill(uint64_t arguments, const uint8_t *_Nonnull strings, size_t length);
LoomBridgeAnswer loom_page_compile_plan(uint64_t name_length, const uint8_t *_Nonnull plan, size_t length);
LoomBridgeAnswer loom_page_schema(const uint8_t *_Nonnull document, size_t length, uint32_t trust);
LoomBridgeAnswer loom_page_translations(const uint8_t *_Nonnull data, size_t length);
LoomBridgeAnswer loom_page_open(const uint8_t *_Nonnull document, size_t length, uint32_t trust, const uint8_t *_Nonnull config, size_t config_length);
typedef void (*LoomPageAsk)(uint64_t host, uint32_t kind, uint64_t request, size_t length);
typedef struct { uint8_t digits[9]; } LoomColorHex;
LoomColorHex loom_color_hex(uint32_t value);
uint64_t loom_color_leaf(uint64_t mode, const char *_Nonnull text, size_t length);
uint32_t loom_color_parse(uint64_t mode, const char *_Nonnull text, size_t length, uint8_t *_Nonnull output, size_t capacity);
LoomBridgeAnswer loom_color_transform(uint64_t reserved, const uint8_t *_Nonnull input, size_t length);
LoomBridgeAnswer loom_expression_reads(uint64_t execution, const uint8_t *_Nonnull input, size_t length);
bool loom_document_valid_name(const char *_Nonnull name, size_t count, size_t limit, bool dotted);
int64_t loom_document_validate(const int32_t *_Nonnull input, size_t count, int32_t root, size_t limit);
uint32_t loom_document_branches(const int32_t *_Nonnull input, size_t count, uint8_t *_Nonnull output, size_t capacity);
uint32_t loom_document_secrets(const int32_t *_Nonnull input, size_t count, uint8_t *_Nonnull output, size_t capacity);
size_t loom_list_patch_limit(size_t old_count, size_t new_count);
uint32_t loom_list_subsequence(const intptr_t *_Nonnull input, size_t count, intptr_t *_Nonnull output, size_t capacity);
uint32_t loom_list_placements(const intptr_t *_Nonnull removed, size_t count, const intptr_t *_Nonnull pairs, size_t length, intptr_t *_Nonnull output, size_t capacity);
double loom_style_extent(const char *_Nonnull text, size_t length, bool percent);
double loom_style_coordinate(double value, bool length);
uint8_t loom_style_direction(const char *_Nonnull name, size_t length);
uint8_t loom_style_text_alignment(const char *_Nonnull name, size_t length);
uint8_t loom_style_elastic(const char *_Nonnull name, size_t length);
uint8_t loom_style_drop_kinds(const uint8_t *_Nonnull input, size_t length);
uint8_t loom_style_node(const char *_Nonnull name, size_t length);
uint16_t loom_style_property(const char *_Nonnull name, size_t length);
uint16_t loom_style_kind_flags(uint8_t id);
uint8_t loom_style_property_flags(uint16_t id);
uint8_t loom_style_alignment(const char *_Nonnull name, size_t length);
uint8_t loom_style_anchor(const char *_Nonnull name, size_t length, bool rtl);
LoomBridgeAnswer loom_property_aliases(uint64_t reserved, const uint8_t *_Nonnull input, size_t length);
LoomBridgeAnswer loom_document_lists(uint64_t reserved, const uint8_t *_Nonnull document, size_t length);
LoomBridgeAnswer loom_document_function_uses(uint64_t reserved, const uint8_t *_Nonnull document, size_t length);
LoomBridgeAnswer loom_expression_prepare(uint64_t reserved, const uint8_t *_Nonnull document, size_t length);
LoomBridgeAnswer loom_expression_evaluate(uint64_t id, uint32_t expression, bool app, const uint8_t *_Nonnull input, size_t length, LoomPageAsk _Nonnull ask);
LoomBridgeAnswer loom_page_open_hosted(const uint8_t *_Nonnull document, size_t length, uint32_t trust, const uint8_t *_Nonnull config, size_t config_length, uint64_t host, LoomPageAsk _Nonnull ask);
bool loom_page_answer(uint64_t request, const uint8_t *_Nonnull answer, size_t length);
LoomBridgeAnswer loom_page_element(uint64_t id, uint32_t instance);
LoomBridgeAnswer loom_page_motion(uint64_t id);
LoomBridgeAnswer loom_page_requirements(const uint8_t *_Nonnull document, size_t length, uint32_t trust, const uint8_t *_Nonnull config, size_t config_length);
LoomBridgeAnswer loom_page_vectors(uint64_t id);
LoomBridgeAnswer loom_page_accessibility_action(uint64_t id, uint64_t revision, uint32_t row, uint32_t action, const uint8_t *_Nonnull input, size_t length);
LoomBridgeAnswer loom_page_accessibility(uint64_t id);
LoomBridgeAnswer loom_page_told(uint64_t id, bool sensitive, double x, double y, double width, double height);
LoomBridgeAnswer loom_page_speech(uint64_t id, uint32_t frame, double time, bool covered);
bool loom_page_announce(uint64_t id, const uint8_t *_Nonnull text, size_t length);
LoomBridgeAnswer loom_page_observe(uint64_t id, const uint8_t *_Nonnull request, size_t length);
LoomBridgeAnswer loom_page_frame(uint64_t id);
LoomBridgeAnswer loom_page_refresh_environment(uint64_t id, const uint8_t *_Nonnull config, size_t length);
LoomBridgeAnswer loom_page_input(uint64_t id, const uint8_t *_Nonnull commands, size_t length);
LoomBridgeAnswer loom_page_point_out(uint64_t id, const uint8_t *_Nonnull commands, size_t length);
LoomBridgeAnswer loom_page_turn(uint64_t id, const uint8_t *_Nullable commands, size_t length);
LoomBridgeAnswer loom_page_step(uint64_t id, const uint8_t *_Nonnull commands, size_t length);
LoomBridgeAnswer loom_page_advance(uint64_t id, const uint8_t *_Nonnull commands, size_t length);

#endif
