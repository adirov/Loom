#ifndef LOOM_AUDIO_H
#define LOOM_AUDIO_H

#include "loom_bridge.h"

typedef struct {
    int64_t max_file_bytes;
    double max_seconds;
    int64_t max_payload_bytes;
    int64_t min_sample_rate;
    int64_t max_sample_rate;
    int64_t max_channels;
} LoomAudioBounds;

typedef struct {
    LoomBridgeAnswer samples;
    int64_t rate;
    int64_t channels;
    uint32_t error;
} LoomAudioResult;

LoomAudioResult loom_audio_decode_file(const uint8_t *_Nonnull input, size_t length, LoomAudioBounds limits, bool wave_only);
bool loom_audio_copy_samples(uint64_t id, float *_Nonnull output, size_t count);

#endif
