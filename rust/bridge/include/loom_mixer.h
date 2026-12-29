#ifndef LOOM_MIXER_H
#define LOOM_MIXER_H

#include "loom_bridge.h"

#define LOOM_MIXER_ATTACH 0u
#define LOOM_MIXER_DETACH 1u
#define LOOM_MIXER_REMOVE 2u
#define LOOM_MIXER_VOLUMES 3u
#define LOOM_MIXER_DISTANCE 4u
#define LOOM_MIXER_LISTENER 5u
#define LOOM_MIXER_PLAY 6u
#define LOOM_MIXER_PAUSE 7u
#define LOOM_MIXER_STOP 8u
#define LOOM_MIXER_VOLUME 9u
#define LOOM_MIXER_PAN 10u
#define LOOM_MIXER_RATE 11u
#define LOOM_MIXER_POSITION 12u
#define LOOM_MIXER_BINAURAL 13u
#define LOOM_MIXER_INTERRUPT 14u

#define LOOM_MIXER_STEREO 0u
#define LOOM_MIXER_SPATIAL 1u
#define LOOM_MIXER_MUSIC 2u

typedef struct { float pan, attenuation; } LoomMixerPlacement;
typedef struct { float x, y, z; } LoomMixerPoint;

#define LOOM_MUSIC_AGAIN 0u
#define LOOM_MUSIC_PLAY 1u
#define LOOM_MUSIC_LOOP 2u
#define LOOM_MUSIC_STOP 3u
#define LOOM_MUSIC_STEP 4u
#define LOOM_MUSIC_END 5u
#define LOOM_MUSIC_DELAY 6u
#define LOOM_MUSIC_RESUME 7u
#define LOOM_MUSIC_RESTART 8u

typedef struct { double began, ends; float volume; bool active, looping; } LoomMusicDeck;
typedef struct {
    LoomMusicDeck first, second;
    double fadeStart, fadeLength, offset;
    float fromFirst, fromSecond, toFirst, toSecond;
    uint32_t current;
    bool named, looping, fading;
} LoomMusicDecks;

LoomBridgeAnswer loom_mixer_new(void);
uint64_t loom_mixer_stage(uint64_t mixer);
uint32_t loom_mixer_render(uint64_t stage, float *_Nonnull output, size_t length);
uint64_t loom_mixer_add_graph(uint64_t mixer);
uint64_t loom_mixer_add_player(uint64_t mixer, uint64_t graph, uint32_t kind);
uint32_t loom_mixer_send(uint64_t mixer, uint32_t order, uint64_t target, const float *_Nonnull values, size_t count);
uint32_t loom_mixer_load(uint64_t mixer, uint64_t player, uint64_t clip, uint32_t loops, double offset);
size_t loom_mixer_bytes(uint64_t mixer, uint64_t player);
bool loom_mixer_sweep(uint64_t mixer, uint32_t all);
LoomBridgeAnswer loom_mixer_clip(uint32_t channels, uint32_t rate, size_t frames);
uint32_t loom_mixer_clip_add(uint64_t clip, const float *_Nonnull samples, size_t count);
uint32_t loom_mixer_clip_read(uint64_t clip, uint32_t channel, size_t start, float *_Nonnull samples, size_t count);
LoomBridgeAnswer loom_mixer_synth(const uint8_t *_Nonnull name, size_t length);
LoomMusicDecks loom_mixer_music(LoomMusicDecks music, uint32_t order, uint32_t flag, double now, double time, double duration, float volume);
LoomMixerPlacement loom_mixer_placement(float pan, LoomMixerPoint offset, float range, float rolloff);
LoomMixerPoint loom_mixer_point(float pan, LoomMixerPoint position, LoomMixerPoint forward, LoomMixerPoint up);

#endif
