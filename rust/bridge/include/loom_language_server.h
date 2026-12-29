#ifndef LOOM_LANGUAGE_SERVER_H
#define LOOM_LANGUAGE_SERVER_H

#include "loom_bridge.h"

LoomBridgeAnswer loom_cli_move(uint64_t page, const uint8_t *_Nonnull input, size_t length);
LoomBridgeAnswer loom_cli_request(uint64_t unused, const uint8_t *_Nonnull input, size_t length);
uint32_t loom_cli_run(uint64_t unused, const uint8_t *_Nonnull launch, size_t length, uint8_t *_Nonnull code, size_t count);

typedef struct { uint64_t token; double time; } LoomMockDue;
LoomBridgeAnswer loom_mock_open(void);
uint64_t loom_mock_schedule(uint64_t id, double time);
void loom_mock_cancel(uint64_t id, uint64_t token);
size_t loom_mock_pick(uint64_t id, const char *_Nonnull key, size_t length, size_t count, uint8_t repeat_last);
uint8_t loom_mock_empty(const char *_Nonnull type, size_t length);
uint8_t loom_mock_report(uint64_t id, const char *_Nonnull key, size_t length);
void loom_mock_reset(uint64_t id, uint8_t scripts);
typedef struct { bool whole, immediate, delayed; } LoomMockEnvelope;
LoomMockEnvelope loom_mock_envelope(bool value, bool reply, bool replies, bool publish, bool error);
double loom_mock_sleep(double millis);
double loom_mock_end(double time, double millis);
LoomMockDue loom_mock_live(uint64_t id);
LoomMockDue loom_mock_next(uint64_t id, double end, size_t delivered);

#endif
