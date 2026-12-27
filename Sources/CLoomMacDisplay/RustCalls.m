#import <Foundation/Foundation.h>
#import "LoomRustCalls.h"

extern bool loom_bridge_read(uint64_t, uint8_t *, size_t) __attribute__((weak_import));
extern bool loom_bridge_free(uint64_t) __attribute__((weak_import));
extern LoomRustAnswer loom_page_open_hosted(const uint8_t *, size_t, uint32_t, const uint8_t *, size_t, uint64_t, LoomRustAsk) __attribute__((weak_import));
extern bool loom_page_answer(uint64_t, const uint8_t *, size_t) __attribute__((weak_import));
extern LoomRustAnswer loom_page_element(uint64_t, uint32_t) __attribute__((weak_import));
extern LoomRustAnswer loom_page_element_into(uint64_t, uint32_t, uint8_t *, size_t) __attribute__((weak_import));
extern LoomRustAnswer loom_page_scene_call(uint64_t,const uint8_t *,size_t) __attribute__((weak_import));
extern double loom_page_scene_fixed(uint64_t,double) __attribute__((weak_import));
extern LoomRustAnswer loom_page_scene_pointer(uint64_t,uint32_t,double,double) __attribute__((weak_import));
extern double loom_page_scene_clock(uint64_t, bool) __attribute__((weak_import));
extern LoomRustAnswer loom_page_audio(uint64_t, uint8_t) __attribute__((weak_import));
extern LoomRustAnswer loom_page_motion(uint64_t) __attribute__((weak_import));
extern LoomRustAnswer loom_page_advance(uint64_t, const uint8_t *, size_t) __attribute__((weak_import));

static const LoomRustAnswer missing = {0, 0, 3};

bool LoomRustRead(uint64_t id, uint8_t *buffer, size_t length) { return loom_bridge_read && loom_bridge_read(id, buffer, length); }
bool LoomRustFree(uint64_t id) { return loom_bridge_free && loom_bridge_free(id); }
LoomRustAnswer LoomRustOpenPage(const uint8_t *document, size_t length, uint32_t trust, const uint8_t *config, size_t configLength, uint64_t host, LoomRustAsk ask) {
    return loom_page_open_hosted ? loom_page_open_hosted(document, length, trust, config, configLength, host, ask) : missing;
}
bool LoomRustReply(uint64_t request, const uint8_t *answer, size_t length) { return loom_page_answer && loom_page_answer(request, answer, length); }
LoomRustAnswer LoomRustElement(uint64_t page, uint32_t instance) { return loom_page_element ? loom_page_element(page, instance) : missing; }
LoomRustAnswer LoomRustElementInto(uint64_t page, uint32_t instance, uint8_t *buffer, size_t capacity) {
    return loom_page_element_into ? loom_page_element_into(page, instance, buffer, capacity) : LoomRustElement(page, instance);
}
LoomRustAnswer LoomRustSceneCall(uint64_t page, const uint8_t *data, size_t length) { return loom_page_scene_call ? loom_page_scene_call(page,data,length) : missing; }
double LoomRustSceneFixed(uint64_t page, double now) { return loom_page_scene_fixed ? loom_page_scene_fixed(page,now) : 0; }
LoomRustAnswer LoomRustScenePointer(uint64_t page, uint32_t phase, double x, double y) { return loom_page_scene_pointer ? loom_page_scene_pointer(page,phase,x,y) : missing; }
double LoomRustSceneClock(uint64_t page, bool tick) { return loom_page_scene_clock ? loom_page_scene_clock(page,tick) : 0; }
LoomRustAnswer LoomRustAudio(uint64_t page, uint8_t allowed) { return loom_page_audio ? loom_page_audio(page, allowed) : missing; }
LoomRustAnswer LoomRustMotion(uint64_t page) { return loom_page_motion ? loom_page_motion(page) : missing; }
LoomRustAnswer LoomRustAdvance(uint64_t page, const uint8_t *commands, size_t length) {
    return loom_page_advance ? loom_page_advance(page, commands, length) : missing;
}
