// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// The header's structs as the C compiler lays them out, for src/lib.rs's layout test, and every
// function taken at the header's type, so a header that does not compile fails the build.

#include <stddef.h>

#include "headshot_engine.h"

#define AT(t, f) offsetof(t, f)

const size_t headshot_engine_c_layout[] = {
    sizeof(headshot_config), AT(headshot_config, backend), AT(headshot_config, models_dir), AT(headshot_config, coreml_dir),
    AT(headshot_config, onnxruntime_path), AT(headshot_config, fov_deg), AT(headshot_config, normal_priority), AT(headshot_config, pose_reads),
    AT(headshot_config, camera_tilt),
    sizeof(headshot_pose), AT(headshot_pose, recentered), AT(headshot_pose, x), AT(headshot_pose, y), AT(headshot_pose, z), AT(headshot_pose, yaw),
    AT(headshot_pose, pitch), AT(headshot_pose, roll), AT(headshot_pose, qw), AT(headshot_pose, qx), AT(headshot_pose, qy), AT(headshot_pose, qz),
    AT(headshot_pose, capture_ns),
    sizeof(headshot_poll), AT(headshot_poll, state), AT(headshot_poll, tracking), AT(headshot_poll, has_pose), AT(headshot_poll, pose),
    AT(headshot_poll, frames_read), AT(headshot_poll, poses), AT(headshot_poll, rate_hz), AT(headshot_poll, latency_p50_ms),
    AT(headshot_poll, latency_p95_ms), AT(headshot_poll, camera_hz), AT(headshot_poll, late_frames), AT(headshot_poll, late_poses),
    AT(headshot_poll, lock_on), AT(headshot_poll, reserved),
    sizeof(headshot_event), AT(headshot_event, type), AT(headshot_event, message_len), AT(headshot_event, width), AT(headshot_event, height),
    AT(headshot_event, reserved), AT(headshot_event, fps), AT(headshot_event, count),
};
const size_t headshot_engine_c_layout_len = sizeof(headshot_engine_c_layout) / sizeof(headshot_engine_c_layout[0]);

void *const headshot_engine_c_functions[] = {
    (void *)headshot_engine_abi_version, (void *)headshot_engine_version, (void *)headshot_engine_now_ns, (void *)headshot_engine_last_error,
    (void *)headshot_session_new, (void *)headshot_session_free, (void *)headshot_session_poll, (void *)headshot_session_pose_at,
    (void *)headshot_session_next_event, (void *)headshot_session_list_cameras, (void *)headshot_session_camera_count,
    (void *)headshot_session_camera_at, (void *)headshot_session_camera, (void *)headshot_session_start, (void *)headshot_session_stop,
    (void *)headshot_session_push_frame, (void *)headshot_session_recenter, (void *)headshot_session_set_fov,
    (void *)headshot_session_set_smoothing, (void *)headshot_session_set_centre, (void *)headshot_session_kept,
    (void *)headshot_session_set_opentrack_port, (void *)headshot_session_set_opentrack_local_only,
    (void *)headshot_session_source, (void *)headshot_session_set_pushed_camera, (void *)headshot_session_set_measured_fov,
    (void *)headshot_session_fov, (void *)headshot_session_measure_tilt,
    (void *)headshot_session_set_response, (void *)headshot_session_set_response_preset,
    (void *)headshot_session_set_opentrack_response,
};
const size_t headshot_engine_c_function_count = sizeof(headshot_engine_c_functions) / sizeof(headshot_engine_c_functions[0]);
