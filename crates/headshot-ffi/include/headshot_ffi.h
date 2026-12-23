// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// The Headshot tracker's pipeline after the pose, for a native program that reads the head
// itself (crates/headshot-ffi/src/lib.rs says what each does).

#ifndef HEADSHOT_FFI_H
#define HEADSHOT_FFI_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct hs_pipeline hs_pipeline;

typedef struct {
    float rect[4];
    const float *points;
    size_t n_points;
    float angles[3];
    float signs[4];
} HsFace;

hs_pipeline *hs_pipeline_new(void);
void hs_pipeline_free(hs_pipeline *p);
char *hs_pipeline_command(hs_pipeline *p, const char *line, int64_t at_ns);
char *hs_pipeline_frame(hs_pipeline *p, const uint8_t *luma, size_t stride, size_t width, size_t height, int64_t capture_ns, int64_t now_ns,
                        const HsFace *face, const char *status, double sent_ms);
void hs_string_free(char *s);

typedef struct {
    const float *data;
    size_t width;
    size_t height;
    uint64_t sent;
} HsTiltInput;

typedef struct {
    size_t width;
    size_t height;
    const float *up;
    const float *up_confidence;
    const float *latitude;
    const float *latitude_confidence;
} HsTiltFields;

void hs_pipeline_tilt_start(hs_pipeline *p);
char *hs_pipeline_tilt_frame(hs_pipeline *p, const uint8_t *luma, size_t stride, size_t width, size_t height, int64_t now_ns, HsTiltInput *input);
char *hs_pipeline_tilt_answer(hs_pipeline *p, uint64_t sent, const HsTiltFields *fields);
char *hs_pipeline_tilt_failed(hs_pipeline *p, uint64_t sent, const char *why);

#ifdef __cplusplus
}
#endif

#endif
