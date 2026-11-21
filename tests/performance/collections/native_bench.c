#include <inttypes.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <windows.h>

extern void *ucell_make_input(uint64_t count);
extern void *ucell_comprehend(void *input);
extern void *ucell_manual_for(void *input);
extern uint64_t ucell_fold(void *input);
extern bool ucell_verify_output(void *output, uint64_t count);

enum { SAMPLES = 7 };

static LONGLONG ticks(void) {
    LARGE_INTEGER timer;
    QueryPerformanceCounter(&timer);
    return timer.QuadPart;
}

static int compare(const void *a, const void *b) {
    const double first = *(const double *)a;
    const double second = *(const double *)b;
    return (first > second) - (first < second);
}

static void measure(const char *label, uint64_t count, void *(*collect)(void *), double ns_per_tick) {
    double samples[SAMPLES];
    for (int sample = -1; sample < SAMPLES; sample++) {
        void *input = ucell_make_input(count);
        void *output = NULL;
        uint64_t sum = 0;
        const LONGLONG begin = ticks();
        if (collect) output = collect(input);
        else sum = ucell_fold(input);
        const LONGLONG end = ticks();
        if (collect) {
            if (!ucell_verify_output(output, count)) abort();
        } else {
            const uint64_t n = count / 2;
            if (sum != 3 * n * (n - 1) + n) abort();
        }
        // These returned ABI buffers own only inline u64 elements.
        free(output);
        free(input);
        if (sample >= 0) samples[sample] = (end - begin) * ns_per_tick;
    }
    qsort(samples, SAMPLES, sizeof(*samples), compare);
    printf("%s,%" PRIu64 ",%.1f,%.3f,%.1f,%.1f\n", label, count, samples[SAMPLES / 2],
           samples[SAMPLES / 2] / count, samples[0], samples[SAMPLES - 1]);
}

int main(void) {
    LARGE_INTEGER frequency;
    QueryPerformanceFrequency(&frequency);
    const double ns_per_tick = 1000000000.0 / frequency.QuadPart;
    puts("case,units,median_ns,ns_per_unit,min_ns,max_ns");
    for (uint64_t count = 512; count <= 8192; count *= 4) {
        measure("comprehend", count, ucell_comprehend, ns_per_tick);
        measure("manual_for", count, ucell_manual_for, ns_per_tick);
        measure("fold", count, NULL, ns_per_tick);
    }
    return 0;
}
