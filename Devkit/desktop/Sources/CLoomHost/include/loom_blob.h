#include "loom_host.h"

size_t loom_blob_layers(float count);
double loom_blob_opacity(size_t depth, float alpha, double ink);
typedef struct { size_t vertices, layers; } LoomBlobOutline;
LoomBlobOutline loom_blob_outline(double width, double height, double tl, double tr, double br, double bl, float time, LoomSeconds points);
static inline LoomBlobOutline loom_blob_outline_copy(double width, double height, double tl, double tr, double br, double bl, float time, double *_Nonnull points, size_t count) {
    return loom_blob_outline(width, height, tl, tr, br, bl, time, (LoomSeconds){points, count});
}
