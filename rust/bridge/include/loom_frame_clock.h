#ifndef LOOM_FRAME_CLOCK_H
#define LOOM_FRAME_CLOCK_H

#include "loom_scroll.h"

typedef struct {
    int64_t divisor, transitions;
    uint8_t reason;
    double recovery_delay, level, trend, peak;
    uint64_t late, missed, overrun, overdue, hot;
    int64_t observed, projected_run;
    double last, changed_at;
    uint8_t stepped_up;
    double warm_since, recovery_since;
    int64_t recovery_count, recovery_warm, probe;
} LoomPacer;

LoomPacer loom_pacer_new(void);
void loom_pacer_resume(LoomPacer *_Nonnull state, double now);
bool loom_pacer_step(LoomPacer *_Nonnull state, double timestamp, double period, double end, double work, double native_period);
int64_t loom_pacer_fitting(LoomPacer state, double demand, double native_period);

typedef struct { float minimum, maximum, preferred; bool valid; } LoomRateChoice;
LoomRateChoice loom_clock_rate(bool fast, bool paced, float rate, float limit, float screen, bool low_power);
double loom_clock_clamp_period(double delta);
double loom_clock_requested_fps(double rate, bool untrusted);
int64_t loom_clock_bench_rate(int64_t requested);
float loom_clock_top_rate(float cap, float screen);
int64_t loom_clock_fixed_divisor(double top, double rate);
int64_t loom_clock_divisor(float screen, float paced, bool fixed, int64_t divisor, bool capped, int64_t pacer);
float loom_clock_paced_rate(int64_t divisor, float top, float requested);
bool loom_clock_should_pace(bool automatic, float screen, float paced, float requested, float top);
double loom_clock_timer_rate(bool fast, float screen, float limit, bool paced, float rate);

typedef struct { double duration, delay, stiffness, damping; } LoomSpringResponse;
LoomSpringResponse loom_clock_spring(double response, double bounce, double delay);
double loom_clock_settling(double mass, double stiffness, double damping);
double loom_clock_settling_duration(double mass, double stiffness, double damping);
double loom_clock_bezier(double a, double b, double c, double d, double progress);
double loom_clock_snap(double a, double b, double c, double d, double progress);
double loom_clock_remaining(double omega, double damping, double velocity, double time);
double loom_clock_residual(double mass, double stiffness, double damping, double velocity, double time);
double loom_clock_spring_progress(double mass, double stiffness, double damping, double span, double duration, double time);
double loom_clock_phase(uint8_t curve, double elapsed, double duration, bool repeats);
double loom_clock_preset(uint8_t preset, double duration, double time);

typedef struct { double omega, damping; } LoomModalSpring;
typedef struct { double from, to; LoomModalSpring spring; double tolerance, initial_velocity; } LoomModalChannel;
typedef struct {
    LoomModalChannel channels[4];
    LoomControlRect modal;
    double duration, width, height, fraction;
} LoomModalMotion;
typedef struct { LoomControlRect rect; double fraction; } LoomModalSample;
typedef struct { double duration; size_t count; } LoomModalPlayback;
LoomModalMotion loom_modal_motion(LoomControlRect control, LoomControlRect modal, bool opening, LoomControlRect start, LoomModalSpring position, LoomModalSpring width, LoomModalSpring height);
bool loom_modal_can_retarget(LoomModalMotion motion, LoomControlRect modal);
LoomModalMotion loom_modal_retarget(LoomModalMotion motion, LoomControlRect modal, double elapsed, LoomModalSpring position, LoomModalSpring width, LoomModalSpring height);
LoomModalSample loom_modal_sample(LoomModalMotion motion, double fraction);
LoomModalPlayback loom_modal_playback(LoomModalMotion motion, double scale);
double loom_modal_size_fraction(LoomModalMotion motion, double width, double height);
double loom_modal_value(LoomModalChannel channel, double time);
double loom_modal_velocity(LoomModalChannel channel, double time);
double loom_modal_settling(LoomModalChannel channel);
double loom_modal_elapsed(double now, double begin, double scale);
double loom_modal_smoothstep(double start, double end, double value);

#endif
