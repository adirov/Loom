#import <stdbool.h>
#import <stddef.h>
#import <stdint.h>

NS_ASSUME_NONNULL_BEGIN

typedef struct { uint64_t id; size_t length; uint32_t state; uint32_t reason; } LoomRustAnswer;
typedef void (*LoomRustAsk)(uint64_t host, uint32_t kind, uint64_t request, size_t length);

bool LoomRustRead(uint64_t id, uint8_t *buffer, size_t length);
bool LoomRustFree(uint64_t id);
LoomRustAnswer LoomRustOpenPage(const uint8_t *document, size_t length, uint32_t trust, const uint8_t *config, size_t configLength, uint64_t host, LoomRustAsk ask);
bool LoomRustReply(uint64_t request, const uint8_t *answer, size_t length);
LoomRustAnswer LoomRustElement(uint64_t page, uint32_t instance);
LoomRustAnswer LoomRustElementInto(uint64_t page, uint32_t instance, uint8_t *buffer, size_t capacity);
LoomRustAnswer LoomRustMotion(uint64_t page);
LoomRustAnswer LoomRustSceneCall(uint64_t page, const uint8_t *data, size_t length);
double LoomRustSceneFixed(uint64_t page, double now);
LoomRustAnswer LoomRustScenePointer(uint64_t page, uint32_t phase, double x, double y);
double LoomRustSceneClock(uint64_t page, bool tick);
LoomRustAnswer LoomRustAudio(uint64_t page, uint8_t allowed);
LoomRustAnswer LoomRustAdvance(uint64_t page, const uint8_t *commands, size_t length);

NS_ASSUME_NONNULL_END
