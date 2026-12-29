#include "loom_host.h"

#if defined(__linux__) && !defined(__ANDROID__)
#include <poll.h>
#include <pthread.h>
#include <stddef.h>
#include <sys/epoll.h>
#include <unistd.h>

int _dispatch_get_main_queue_handle_4CF(void);

static int main_queue_watcher = -1;

static void *watch_main_queue(void *context) {
    struct epoll_event event;
    while (1) {
        if (epoll_wait(main_queue_watcher, &event, 1, -1) > 0) {
            loom_host_signal();
        }
    }
    return context;
}

bool loom_host_watch_main_queue(void) {
    if (main_queue_watcher >= 0) {
        return true;
    }
    int watcher = epoll_create1(EPOLL_CLOEXEC);
    if (watcher < 0) {
        return false;
    }
    struct epoll_event wake = {.events = EPOLLIN | EPOLLET};
    pthread_t thread;
    main_queue_watcher = watcher;
    if (epoll_ctl(watcher, EPOLL_CTL_ADD, _dispatch_get_main_queue_handle_4CF(), &wake) != 0 || pthread_create(&thread, NULL, watch_main_queue, NULL) != 0) {
        main_queue_watcher = -1;
        close(watcher);
        return false;
    }
    pthread_detach(thread);
    return true;
}

bool loom_host_main_queue_waits(void) {
    struct pollfd queue = {.fd = _dispatch_get_main_queue_handle_4CF(), .events = POLLIN};
    return poll(&queue, 1, 0) > 0;
}
#endif

#ifdef _WIN32
#include <windows.h>

HANDLE _dispatch_get_main_queue_handle_4CF(void);
void _dispatch_main_queue_callback_4CF(void *context);

void loom_host_run_main_queue(void) {
    WaitForSingleObject(_dispatch_get_main_queue_handle_4CF(), 0);
    _dispatch_main_queue_callback_4CF(NULL);
}

static PTP_WAIT main_queue_wait;
static void (*main_queue_filled)(void);

static void CALLBACK report_main_queue(PTP_CALLBACK_INSTANCE instance, void *context, PTP_WAIT wait, TP_WAIT_RESULT result) {
    SetEvent(_dispatch_get_main_queue_handle_4CF());
    main_queue_filled();
}

bool loom_host_watch_main_queue(void (*filled)(void)) {
    if (!main_queue_wait) {
        main_queue_filled = filled;
        main_queue_wait = CreateThreadpoolWait(report_main_queue, NULL, NULL);
    }
    return main_queue_wait != NULL;
}

void loom_host_hold_main_queue(bool held) {
    if (!main_queue_wait) {
        return;
    }
    HANDLE queue = _dispatch_get_main_queue_handle_4CF();
    SetThreadpoolWait(main_queue_wait, held ? NULL : queue, NULL);
    if (held) {
        WaitForThreadpoolWaitCallbacks(main_queue_wait, FALSE);
        SetEvent(queue);
    }
}
#endif

#ifdef LOOM_ANDROID_DEMO
void loom_specks(LoomSpecks specks) {
    for (size_t i = 0; i < specks.length; i++) {
        LoomSpeck speck = specks.data[i];
        loom_quad(speck.x, speck.y, speck.w, speck.h, 0, 0, 0, 0, speck.color, 0, 0);
    }
}
void loom_shadow(float x, float y, float w, float h, float tl, float tr, float br, float bl, float dx, float dy, float blur, float spread, bool inset, uint32_t color) { }
void loom_cursor(uint32_t kind) { }
bool loom_pointer_lock(void) { return 0; }
bool loom_pointer_locked(void) { return 0; }
LoomPointerMove loom_pointer_move(void) { return (LoomPointerMove){0}; }
void loom_pointer_unlock(void) { }
void loom_smooth_corners(bool on) { }
bool loom_group_begin(float x, float y, float w, float h, bool clears) { return false; }
void loom_group_next(void) { }
bool loom_group_end(uint32_t kind, float opacity) { return false; }
void loom_blend(uint32_t mode, bool linear) { }
bool loom_path_cycle(LoomColors colors, double time, double every) { return false; }
void loom_part_begin(void) { }
uint32_t loom_part_end(double wait, double (*draw)(uint32_t part, double elapsed)) { return 0; }
bool loom_glass_supported(void) { return 0; }
bool loom_renderer_is_software(void) { return 0; }
bool loom_glass(LoomGlassProgram program) { return 0; }
LoomLabelMask loom_label_mask(const char *_Nonnull text, const char *_Nonnull family, float size, float weight, uint32_t flags, float scale, float x, float y, bool light) { return (LoomLabelMask){0}; }
bool loom_label_mask_read(LoomMaskBuffer pixels) { return 0; }
LoomGlyphAtlases *loom_atlases_open(size_t limit) { return NULL; }
void loom_atlases_close(LoomGlyphAtlases *cache) {}
size_t loom_atlases_made(const LoomGlyphAtlases *cache) { return 0; }
size_t loom_atlases_pixels(const LoomGlyphAtlases *cache) { return 0; }
bool loom_atlases_request(LoomGlyphAtlases *cache, uint64_t slot, int64_t turn) { return false; }
LoomGlyphImage loom_atlases_render(LoomGlyphAtlases *cache, uint64_t slot, int64_t turn, const char *text, LoomProgramWords lengths,
    const char *family, float size, float weight, uint32_t flags, double ascent, double descent, double scale, bool outline) { return (LoomGlyphImage){0}; }
bool loom_atlases_read(LoomGlyphAtlases *cache, LoomHostGlyphCells cells, LoomMaskBuffer bgra) { return false; }
void loom_shader_argument(float x, float y, float z, float w) { }
bool loom_shader_paint(uint32_t kind, float time, float x, float y, float w, float h, float ix, float iy, float iw, float ih, float tl, float tr, float br, float bl, float opacity) { return 1; }
uint32_t loom_program_open(LoomProgramWords words) { return 0; }
void loom_program_close(uint32_t program) { }
float loom_program_cost(uint32_t program) { return 0; }
bool loom_program_picture(uint32_t program, float time, float across, float down, uint32_t columns, LoomMaskBuffer bgra) { return 0; }
uint32_t loom_image_open(const char *_Nonnull path) { return 0; }
void loom_image_close(uint32_t id) { }
uint64_t loom_image_session(void) { return 0; }
uint32_t loom_image_state(uint32_t id) { return 0; }
uint32_t loom_image_width(uint32_t id) { return 0; }
uint32_t loom_image_height(uint32_t id) { return 0; }
uint32_t loom_image_frame_count(uint32_t id) { return 0; }
bool loom_image_frame_starts(uint32_t id, LoomSeconds seconds) { return 0; }
double loom_image_duration(uint32_t id) { return 0; }
uint32_t loom_image_create(void) { return 0; }
void loom_image_close(uint32_t id) { }
bool loom_image_read(uint32_t id, LoomMaskBuffer bgra) { return 0; }
bool loom_image_visible(uint32_t id) { return 0; }
uint32_t loom_image_from(LoomPixels bgra, uint32_t width) { return 0; }
LoomPageImage loom_host_page_borrowed_picture(uint32_t id, double scale, bool is_template, bool hosted, bool lent, uint32_t leaving, double leaving_scale, double arrival) { return loom_page_image_miss(LoomPictureFailed); }
LoomPageImage loom_proof_catalog_picture(const char *name, bool dark) { return (LoomPageImage){0}; }
LoomImageSamples *loom_samples_open(void) { return NULL; }
void loom_samples_close(LoomImageSamples *cache) {}
void loom_samples_begin(LoomImageSamples *cache) {}
void loom_samples_discard(LoomImageSamples *cache, uint32_t id) {}
size_t loom_samples_nearest_count(const LoomImageSamples *cache, uint32_t id) { return 0; }
uint32_t loom_samples_get(LoomImageSamples *cache, uint32_t id, bool nearest, double width, double height, uint64_t ticket) { return id; }
LoomDerivedImage loom_image_derive(LoomPixels bgra, uint32_t width) { return (LoomDerivedImage){0, 0}; }
bool loom_image_derived_exists(LoomDerivedImage image) { return false; }
void loom_image_close_derived(LoomDerivedImage image) { }
bool loom_image_paint(uint32_t id, double time, float x, float y, float w, float h, float ix, float iy, float iw, float ih, float tl, float tr, float br, float bl, uint32_t tint, float opacity, float grows) { return 0; }
bool loom_image_blur(uint32_t id, double time, float x, float y, float w, float h, float ix, float iy, float iw, float ih, float vx, float vy, float vw, float vh, float tl, float tr, float br, float bl, float sigma, uint32_t tint, float opacity) { return 0; }
bool loom_pattern_paint(uint32_t id, uint32_t mode, bool linear, float x, float y, float w, float h, float tx, float ty, float tw, float th, uint32_t columns, float tl, float tr, float br, float bl, float opacity) { return 0; }
bool loom_backdrop(float x, float y, float w, float h, float tl, float tr, float br, float bl, LoomBackdrop look, LoomLevels levels) { return 0; }
void loom_blur_begin(void) { }
bool loom_blur_end(float sigma) { return 0; }
bool loom_still_begin(float sigma, float w, float h, float scale, float x, float y) { return 0; }
bool loom_still_end(float sigma, float scale, float x, float y, float opacity) { return 0; }
void loom_round_begin(void) { }
void loom_round_end(float x, float y, float w, float h, float tl, float tr, float br, float bl, bool smooth) { }
void loom_shade_begin(void) { }
bool loom_shade_end(float dx, float dy, float sigma, uint32_t color) { return 0; }
void loom_snapshot_begin(void) { }
void loom_snapshot_paint(uint32_t image, float x, float y, float w, float h, float opacity) { }
uint64_t loom_snapshot_mark(void) { return 0; }
bool loom_snapshot_previous(uint32_t image, uint64_t start, uint64_t end, float x, float y, float w, float h) { return 0; }
bool loom_snapshot_children(uint32_t image, float w, float h) { return 0; }
bool loom_snapshot_end(uint32_t image, float x, float y, float w, float h) { return 0; }
bool loom_turn_begin(void) { return 0; }
void loom_turn_clip(float x, float y, float w, float h, float tl, float tr, float br, float bl) { }
void loom_turn_depth(float p, float q, float r) { }
bool loom_turn_end(float a, float b, float c, float d, float tx, float ty, float opacity) { return 0; }
void loom_reveal_begin(void) { }
bool loom_reveal_end(float w, float h, float radius, bool inverted, float a, float b, float c, float d, float x, float y) { return 0; }
void loom_bend_begin(void) { }
bool loom_bend_end(float height, float fade, float above, LoomBendValues geometry, LoomBendValues alphas) { return 0; }
void loom_effect_begin(float x, float y, float w, float h, float reach) { }
void loom_effect_pass(float across, float down, uint32_t flags, float x, float y, float w, float h) { }
bool loom_effect_end(uint32_t kind, float time, float x, float y, float w, float h, float across, float down, LoomBendValues starts, uint32_t columns) { return 0; }
bool loom_pixels_paint(LoomPixels bgra, uint32_t width, float x, float y, float w, float h, float ix, float iy, float iw, float ih, float tl, float tr, float br, float bl, float opacity) { return 0; }
bool loom_drawing_begin(uint32_t width, uint32_t height) { return 0; }
void loom_drawing_place(LoomMatrix matrix) { }
void loom_drawing_shade(LoomShade shade) { }
void loom_drawing_clip(bool even_odd) { }
void loom_drawing_open_group(float opacity, bool clipped) { }
void loom_drawing_close_group(void) { }
void loom_drawing_fill(uint32_t color, bool even_odd) { }
void loom_drawing_stroke(uint32_t color, LoomStroke stroke) { }
bool loom_drawing_end(uint64_t key, uint32_t tint) { return 0; }
bool loom_drawing_group_read(LoomDrawingArea area, LoomMaskBuffer bgra) { return 0; }
bool loom_drawing_group_write(LoomDrawingArea area, LoomMaskBuffer bgra) { return 0; }
bool loom_drawing_paint(uint64_t key, float x, float y, float w, float h, float ix, float iy, float iw, float ih, float tl, float tr, float br, float bl, float opacity) { return 0; }
void loom_host_field(uint32_t session, const char *_Nonnull text, bool secure, uint32_t anchor, uint32_t caret, uint32_t marked_start, uint32_t marked_end, float x, float y, float w, float h) { }
void loom_host_keyboard(uint32_t session, bool waits, bool asked) { }
void loom_host_offer_field(uint32_t session) { }
void loom_host_copy(const char *_Nonnull text) { }
bool loom_host_drag_text(const char *_Nonnull text) { return 0; }
void loom_host_open_url(const char *_Nonnull url) { }
bool loom_access_active(void) { return 0; }
uint32_t loom_access_frame(void) { return 0; }
bool loom_access_screen_reader(void) { return 0; }
void loom_access_node(uint64_t id, uint32_t part, LoomAccessNode node, const char *_Nonnull label, const char *_Nonnull value, const char *_Nonnull help) { }
void loom_access_selected_word(const char *_Nonnull word) { }
void loom_access_action(const char *_Nonnull name) { }
void loom_access_run(LoomAccessRun run) { }
void loom_access_character(uint8_t bytes, bool starts_word, float x, float width) { }
void loom_access_selection(uint32_t anchor_run, uint32_t anchor_character, uint32_t run, uint32_t character) { }
#endif
