// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// HeadshotSession: a session of the C API (crates/headshot-engine/include/headshot_engine.h)
// for GDScript, one to one. The HeadshotTracker node (project/addons/headshot) drives it; a game
// that wants its own handling uses it directly.

#ifndef HEADSHOT_GODOT_SESSION_H
#define HEADSHOT_GODOT_SESSION_H

#include <godot_cpp/classes/ref_counted.hpp>
#include <godot_cpp/variant/array.hpp>
#include <godot_cpp/variant/dictionary.hpp>
#include <godot_cpp/variant/packed_byte_array.hpp>
#include <godot_cpp/variant/string.hpp>

#include "engine_api.h"

namespace godot {

class HeadshotSession : public RefCounted {
    GDCLASS(HeadshotSession, RefCounted)

    const HeadshotApi *api = nullptr;
    headshot_session *session = nullptr;
    String error;

    // The API, or false with why in `error`; and the session open, or false with why.
    bool loaded();
    bool open_now();
    // A call's code, its message kept for last_error() when it failed.
    int done(int32_t code);

protected:
    static void _bind_methods();

public:
    ~HeadshotSession() override;

    // The folder this extension's library is in, where the engine library and ONNX Runtime's are.
    static String library_folder();
    // Whether the engine library loads here, and why not.
    static bool available();
    static String unavailable_reason();
    static int64_t now_ns();
    static String version();

    int open(const Dictionary &config);
    void close();
    bool is_open() const;
    String last_error() const;

    Dictionary poll();
    Dictionary pose_at(int64_t now);
    Dictionary next_event();
    int list_cameras();
    Array cameras();
    Dictionary camera();
    int start(const String &camera_id);
    int stop();
    int push_frame(const PackedByteArray &luma, int64_t stride, int64_t width, int64_t height, int64_t capture_ns);
    int recenter();
    int set_fov(double fov_deg);
    int set_smoothing(const String &filter, double amount, double headlock_moves, double after_headlock, const String &after_headlock_filter);
    int set_centre(const String &kept);
    String kept();
    int set_opentrack_port(int64_t port);
    int set_opentrack_local_only(bool local_only);
    int set_response(int64_t axis, double sensitivity, bool linked, const PackedVector2Array &pos, const PackedVector2Array &neg);
    int set_response_preset(const String &preset);
    int set_opentrack_response(bool on);
    int source();
};

}  // namespace godot

#endif
