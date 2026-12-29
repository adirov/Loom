#ifndef LOOM_TEXT_CHECKING_H
#define LOOM_TEXT_CHECKING_H

#include "loom_bridge.h"

typedef struct { intptr_t location, length; } LoomCheckingRange;
typedef struct { size_t count; bool skips; LoomCheckingRange skipped; } LoomCheckingFlags;
typedef struct { double y, size; size_t count; } LoomCheckingDots;

LoomCheckingRange loom_checking_clamp(LoomCheckingRange range, intptr_t length);
LoomCheckingRange loom_checking_record(bool waits, LoomCheckingRange pending, LoomCheckingRange edited, intptr_t delta, intptr_t length);
bool loom_checking_rechecks(LoomCheckingRange skipped, LoomCheckingRange selection);
LoomCheckingFlags loom_checking_classify(intptr_t *_Nonnull rows, size_t count, bool typing, intptr_t caret, intptr_t length);
intptr_t loom_checking_mark(intptr_t state);
intptr_t loom_checking_next(const intptr_t *_Nonnull locations, size_t count, LoomCheckingRange selection);
LoomCheckingDots loom_checking_dots(double line_min_y, double line_max_y, double baseline, double min_x, double max_x, double inset,
                                    double origin_y, double *_Nullable places, size_t count);
uint32_t loom_typing_kinds(bool quote, bool separator, bool quotes, bool dashes, bool corrections, bool replacements);
size_t loom_typing_plan(const intptr_t *_Nonnull rows, size_t count, intptr_t caret, intptr_t typed, size_t *_Nonnull order);
intptr_t loom_typing_caret(intptr_t caret, const intptr_t *_Nonnull rows, size_t count, intptr_t length);
LoomBridgeAnswer loom_typing_substitutions(const uint16_t *_Nonnull letters, size_t count, size_t shift, bool quotes, bool dashes,
                                           const uint16_t *_Nonnull marks, size_t marks_count);

#endif
