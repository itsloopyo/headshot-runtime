// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

#include "headshot_session.h"

#include <godot_cpp/classes/project_settings.hpp>
#include <godot_cpp/core/class_db.hpp>
#include <godot_cpp/core/error_macros.hpp>
#include <godot_cpp/godot.hpp>
#include <vector>

using namespace godot;

namespace {

// A code the C API does not have, for a session used before it opened or after it failed to
// (bound as HEADSHOT_ERR_NOT_OPEN).
const int NOT_OPEN = -100;

std::string utf8(const String &s) {
    CharString c = s.utf8();
    return std::string(c.get_data(), c.length());
}

// Worked out once: headshot_api loads the library only once, so its answer never changes.
// (now_ns asks for it every frame.)
const HeadshotApi *the_api(String &why) {
    static std::string w;
    static const HeadshotApi *const api = headshot_api(utf8(HeadshotSession::library_folder()), w);
    if (!api) why = String::utf8(w.c_str());
    return api;
}

Dictionary pose_dict(const headshot_pose &p) {
    Dictionary d;
    d["x"] = p.x;
    d["y"] = p.y;
    d["z"] = p.z;
    d["yaw"] = p.yaw;
    d["pitch"] = p.pitch;
    d["roll"] = p.roll;
    d["qw"] = p.qw;
    d["qx"] = p.qx;
    d["qy"] = p.qy;
    d["qz"] = p.qz;
    d["capture_ns"] = p.capture_ns;
    d["recentered"] = p.recentered != 0;
    return d;
}

}  // namespace

String HeadshotSession::library_folder() {
    String path;
    internal::gdextension_interface_get_library_path(internal::library, &path);
    // (In the editor it may be given as a project path.)
    if (path.begins_with("res://") || path.begins_with("user://")) path = ProjectSettings::get_singleton()->globalize_path(path);
    return path.get_base_dir();
}

bool HeadshotSession::available() {
    String why;
    return the_api(why) != nullptr;
}

String HeadshotSession::unavailable_reason() {
    String why;
    the_api(why);
    return why;
}

int64_t HeadshotSession::now_ns() {
    String why;
    const HeadshotApi *api = the_api(why);
    ERR_FAIL_NULL_V_MSG(api, 0, "headshot_engine is not loaded: " + why);
    return api->now_ns();
}

String HeadshotSession::version() {
    String why;
    const HeadshotApi *api = the_api(why);
    ERR_FAIL_NULL_V_MSG(api, String(), "headshot_engine is not loaded: " + why);
    char buf[64];
    api->version(buf, sizeof buf);
    return String::utf8(buf);
}

bool HeadshotSession::loaded() {
    if (api) return true;
    api = the_api(error);
    return api != nullptr;
}

bool HeadshotSession::open_now() {
    if (!loaded()) return false;
    if (!session) {
        error = "the session is not open";
        return false;
    }
    return true;
}

int HeadshotSession::done(int32_t code) {
    if (code < 0) error = String::utf8(headshot_last_error(api).c_str());
    return code;
}

HeadshotSession::~HeadshotSession() {
    close();
}

int HeadshotSession::open(const Dictionary &config) {
    if (!loaded()) return NOT_OPEN;
    if (session) {
        error = "the session is open already";
        return HEADSHOT_ERR_STATE;
    }
    std::string models = utf8(config.get("models_dir", String()));
    std::string coreml = utf8(config.get("coreml_dir", String()));
    std::string ort = utf8(config.get("onnxruntime_path", String()));
    headshot_config c{};
    c.size = sizeof c;
    c.backend = int32_t(config.get("backend", 0));
    c.models_dir = models.c_str();
    c.coreml_dir = coreml.empty() ? nullptr : coreml.c_str();
    // (Unset: the library beside headshot_engine's.)
    c.onnxruntime_path = ort.empty() ? nullptr : ort.c_str();
    c.fov_deg = double(config.get("fov_deg", 0.0));
    c.normal_priority = bool(config.get("normal_priority", false)) ? 1 : 0;
    c.pose_reads = int32_t(config.get("pose_reads", 0));
    c.camera_tilt = int32_t(config.get("camera_tilt", 0));
    return done(api->session_new(&c, &session));
}

void HeadshotSession::close() {
    if (session) api->session_free(session);
    session = nullptr;
}

bool HeadshotSession::is_open() const {
    return session != nullptr;
}

String HeadshotSession::last_error() const {
    return error;
}

Dictionary HeadshotSession::poll() {
    Dictionary d;
    if (!open_now()) return d;
    headshot_poll p{};
    p.size = sizeof p;
    if (done(api->session_poll(session, &p)) < 0) return d;
    d["state"] = p.state;
    d["tracking"] = p.tracking != 0;
    d["pose"] = p.has_pose ? Variant(pose_dict(p.pose)) : Variant();
    d["frames_read"] = int64_t(p.frames_read);
    d["poses"] = int64_t(p.poses);
    d["rate_hz"] = p.rate_hz;
    d["latency_p50_ms"] = p.latency_p50_ms;
    d["latency_p95_ms"] = p.latency_p95_ms;
    d["camera_hz"] = p.camera_hz;
    d["late_frames"] = int64_t(p.late_frames);
    d["late_poses"] = int64_t(p.late_poses);
    d["lock_on"] = p.lock_on;
    return d;
}

Dictionary HeadshotSession::pose_at(int64_t now) {
    if (!open_now()) return Dictionary();
    headshot_pose p{};
    p.size = sizeof p;
    return done(api->session_pose_at(session, now, &p)) == 1 ? pose_dict(p) : Dictionary();
}

Dictionary HeadshotSession::next_event() {
    Dictionary d;
    if (!open_now()) return d;
    headshot_event e{};
    e.size = sizeof e;
    char message[4096];
    if (done(api->session_next_event(session, &e, message, sizeof message)) != 1) return d;
    d["type"] = e.type;
    // (A message the buffer could not hold is cut: say so.)
    d["message"] = String::utf8(message) + (e.message_len >= sizeof message ? String::chr(0x2026) : String());
    d["width"] = int64_t(e.width);
    d["height"] = int64_t(e.height);
    d["fps"] = e.fps;
    d["count"] = int64_t(e.count);
    return d;
}

int HeadshotSession::list_cameras() {
    return open_now() ? done(api->session_list_cameras(session)) : NOT_OPEN;
}

Array HeadshotSession::cameras() {
    Array all;
    if (!open_now()) return all;
    // (An empty list says why in last_error, or that there are no cameras when it is empty.)
    error = String();
    int32_t count = done(api->session_camera_count(session));
    for (int32_t i = 0; i < count; i++) {
        char id[1024], label[1024];
        if (done(api->session_camera_at(session, uint32_t(i), id, sizeof id, label, sizeof label)) < 0) return Array();
        Dictionary c;
        c["id"] = String::utf8(id);
        c["label"] = String::utf8(label);
        all.push_back(c);
    }
    return all;
}

Dictionary HeadshotSession::camera() {
    Dictionary c;
    if (!open_now()) return c;
    char id[1024], label[1024];
    if (done(api->session_camera(session, id, sizeof id, label, sizeof label)) < 0) return c;
    c["id"] = String::utf8(id);
    c["label"] = String::utf8(label);
    return c;
}

int HeadshotSession::start(const String &camera_id) {
    if (!open_now()) return NOT_OPEN;
    std::string id = utf8(camera_id);
    return done(api->session_start(session, id.empty() ? nullptr : id.c_str()));
}

int HeadshotSession::stop() {
    return open_now() ? done(api->session_stop(session)) : NOT_OPEN;
}

int HeadshotSession::push_frame(const PackedByteArray &luma, int64_t stride, int64_t width, int64_t height, int64_t capture_ns) {
    if (!open_now()) return NOT_OPEN;
    if (width <= 0 || height <= 0 || stride < width || luma.size() < stride * (height - 1) + width) {
        error = vformat("a frame of %d by %d with rows %d bytes apart is not valid, or does not fit in the %d bytes given", width, height, stride, luma.size());
        return HEADSHOT_ERR_ARGUMENT;
    }
    return done(api->session_push_frame(session, luma.ptr(), size_t(stride), uint32_t(width), uint32_t(height), capture_ns));
}

int HeadshotSession::recenter() {
    return open_now() ? done(api->session_recenter(session)) : NOT_OPEN;
}

int HeadshotSession::set_fov(double fov_deg) {
    return open_now() ? done(api->session_set_fov(session, fov_deg)) : NOT_OPEN;
}

int HeadshotSession::set_smoothing(const String &filter, double amount, double headlock_moves, double after_headlock, const String &after_headlock_filter) {
    if (!open_now()) return NOT_OPEN;
    std::string f = utf8(filter), after = utf8(after_headlock_filter);
    return done(api->session_set_smoothing(session, f.c_str(), amount, headlock_moves, after_headlock, after.empty() ? nullptr : after.c_str()));
}

int HeadshotSession::set_opentrack_port(int64_t port) {
    if (!open_now()) return NOT_OPEN;
    if (port < 0 || port > 65535) {
        error = vformat("the UDP port is %d: it must be from 1 to 65535, or 0 for none", port);
        return HEADSHOT_ERR_ARGUMENT;
    }
    return done(api->session_set_opentrack_port(session, int32_t(port)));
}

int HeadshotSession::set_opentrack_local_only(bool local_only) {
    if (!open_now()) return NOT_OPEN;
    return done(api->session_set_opentrack_local_only(session, local_only ? 1 : 0));
}

int HeadshotSession::set_response(int64_t axis, double sensitivity, bool linked, const PackedVector2Array &pos, const PackedVector2Array &neg) {
    if (!open_now()) return NOT_OPEN;
    if (axis < HEADSHOT_AXIS_YAW || axis > HEADSHOT_AXIS_Z) {
        error = vformat("the axis is %d: it must be a HEADSHOT_AXIS_ constant", axis);
        return HEADSHOT_ERR_ARGUMENT;
    }
    auto doubles = [](const PackedVector2Array &points) {
        std::vector<double> out;
        for (int64_t i = 0; i < points.size(); i++) {
            out.push_back(points[i].x);
            out.push_back(points[i].y);
        }
        return out;
    };
    std::vector<double> p = doubles(pos), n = doubles(neg);
    return done(api->session_set_response(session, int32_t(axis), sensitivity, linked ? 1 : 0, p.data(), uint32_t(pos.size()), n.data(), uint32_t(neg.size())));
}

int HeadshotSession::set_response_preset(const String &preset) {
    if (!open_now()) return NOT_OPEN;
    std::string p = utf8(preset);
    return done(api->session_set_response_preset(session, p.c_str()));
}

int HeadshotSession::set_opentrack_response(bool on) {
    return open_now() ? done(api->session_set_opentrack_response(session, on ? 1 : 0)) : NOT_OPEN;
}

int HeadshotSession::source() {
    return open_now() ? done(api->session_source(session)) : NOT_OPEN;
}

int HeadshotSession::set_centre(const String &kept) {
    if (!open_now()) return NOT_OPEN;
    std::string k = utf8(kept);
    return done(api->session_set_centre(session, k.c_str()));
}

String HeadshotSession::kept() {
    if (!open_now()) return String();
    char buf[4096];
    int32_t len = done(api->session_kept(session, buf, sizeof buf));
    if (len < 0) return String();
    if (size_t(len) >= sizeof buf) {
        error = "the kept centre is longer than this extension reads";
        return String();
    }
    return len ? String::utf8(buf) : String();
}

void HeadshotSession::_bind_methods() {
    ClassDB::bind_static_method("HeadshotSession", D_METHOD("library_folder"), &HeadshotSession::library_folder);
    ClassDB::bind_static_method("HeadshotSession", D_METHOD("available"), &HeadshotSession::available);
    ClassDB::bind_static_method("HeadshotSession", D_METHOD("unavailable_reason"), &HeadshotSession::unavailable_reason);
    ClassDB::bind_static_method("HeadshotSession", D_METHOD("now_ns"), &HeadshotSession::now_ns);
    ClassDB::bind_static_method("HeadshotSession", D_METHOD("version"), &HeadshotSession::version);
    ClassDB::bind_method(D_METHOD("open", "config"), &HeadshotSession::open);
    ClassDB::bind_method(D_METHOD("close"), &HeadshotSession::close);
    ClassDB::bind_method(D_METHOD("is_open"), &HeadshotSession::is_open);
    ClassDB::bind_method(D_METHOD("last_error"), &HeadshotSession::last_error);
    ClassDB::bind_method(D_METHOD("poll"), &HeadshotSession::poll);
    ClassDB::bind_method(D_METHOD("pose_at", "now_ns"), &HeadshotSession::pose_at);
    ClassDB::bind_method(D_METHOD("next_event"), &HeadshotSession::next_event);
    ClassDB::bind_method(D_METHOD("list_cameras"), &HeadshotSession::list_cameras);
    ClassDB::bind_method(D_METHOD("cameras"), &HeadshotSession::cameras);
    ClassDB::bind_method(D_METHOD("camera"), &HeadshotSession::camera);
    ClassDB::bind_method(D_METHOD("start", "camera_id"), &HeadshotSession::start);
    ClassDB::bind_method(D_METHOD("stop"), &HeadshotSession::stop);
    ClassDB::bind_method(D_METHOD("push_frame", "luma", "stride", "width", "height", "capture_ns"), &HeadshotSession::push_frame);
    ClassDB::bind_method(D_METHOD("recenter"), &HeadshotSession::recenter);
    ClassDB::bind_method(D_METHOD("set_fov", "fov_deg"), &HeadshotSession::set_fov);
    ClassDB::bind_method(D_METHOD("set_opentrack_port", "port"), &HeadshotSession::set_opentrack_port);
    ClassDB::bind_method(D_METHOD("set_opentrack_local_only", "local_only"), &HeadshotSession::set_opentrack_local_only);
    ClassDB::bind_method(D_METHOD("set_response", "axis", "sensitivity", "linked", "pos", "neg"), &HeadshotSession::set_response, DEFVAL(PackedVector2Array()));
    ClassDB::bind_method(D_METHOD("set_response_preset", "preset"), &HeadshotSession::set_response_preset);
    ClassDB::bind_method(D_METHOD("set_opentrack_response", "on"), &HeadshotSession::set_opentrack_response);
    ClassDB::bind_method(D_METHOD("source"), &HeadshotSession::source);
    // (The runtime's own headlock_moves and after_headlock, WEBCAM_SMOOTHING in crates/headshot/src/output.rs.)
    ClassDB::bind_method(D_METHOD("set_smoothing", "filter", "amount", "headlock_moves", "after_headlock", "after_headlock_filter"), &HeadshotSession::set_smoothing, DEFVAL(0.25), DEFVAL(0.35), DEFVAL(String()));
    ClassDB::bind_method(D_METHOD("set_centre", "kept"), &HeadshotSession::set_centre);
    ClassDB::bind_method(D_METHOD("kept"), &HeadshotSession::kept);

    BIND_CONSTANT(HEADSHOT_OK);
    BIND_CONSTANT(HEADSHOT_ERR_NULL);
    BIND_CONSTANT(HEADSHOT_ERR_SIZE);
    BIND_CONSTANT(HEADSHOT_ERR_ARGUMENT);
    BIND_CONSTANT(HEADSHOT_ERR_STATE);
    BIND_CONSTANT(HEADSHOT_ERR_BUSY);
    BIND_CONSTANT(HEADSHOT_ERR_INTERNAL);
    ClassDB::bind_integer_constant(get_class_static(), "", "HEADSHOT_ERR_NOT_OPEN", NOT_OPEN);
    BIND_CONSTANT(HEADSHOT_BACKEND_DEFAULT);
    BIND_CONSTANT(HEADSHOT_BACKEND_NEURAL_ENGINE);
    BIND_CONSTANT(HEADSHOT_BACKEND_GPU);
    BIND_CONSTANT(HEADSHOT_BACKEND_ALL);
    BIND_CONSTANT(HEADSHOT_BACKEND_COREML_CPU);
    BIND_CONSTANT(HEADSHOT_BACKEND_ONNX_RUNTIME);
    BIND_CONSTANT(HEADSHOT_POSE_READS_DEFAULT);
    BIND_CONSTANT(HEADSHOT_POSE_READS_ALL);
    BIND_CONSTANT(HEADSHOT_POSE_READS_SPREAD);
    BIND_CONSTANT(HEADSHOT_POSE_READS_FOUR);
    BIND_CONSTANT(HEADSHOT_POSE_READS_ONE);
    BIND_CONSTANT(HEADSHOT_AXIS_YAW);
    BIND_CONSTANT(HEADSHOT_AXIS_PITCH);
    BIND_CONSTANT(HEADSHOT_AXIS_ROLL);
    BIND_CONSTANT(HEADSHOT_AXIS_X);
    BIND_CONSTANT(HEADSHOT_AXIS_Y);
    BIND_CONSTANT(HEADSHOT_AXIS_Z);
    BIND_CONSTANT(HEADSHOT_CAMERA_TILT_DEFAULT);
    BIND_CONSTANT(HEADSHOT_CAMERA_TILT_ON);
    BIND_CONSTANT(HEADSHOT_CAMERA_TILT_OFF);
    BIND_CONSTANT(HEADSHOT_STATE_LOADING);
    BIND_CONSTANT(HEADSHOT_STATE_READY);
    BIND_CONSTANT(HEADSHOT_STATE_STARTING);
    BIND_CONSTANT(HEADSHOT_STATE_STARTED);
    BIND_CONSTANT(HEADSHOT_STATE_FAILED);
    BIND_CONSTANT(HEADSHOT_EVENT_READY);
    BIND_CONSTANT(HEADSHOT_EVENT_STARTED);
    BIND_CONSTANT(HEADSHOT_EVENT_START_FAILED);
    BIND_CONSTANT(HEADSHOT_EVENT_ENDED);
    BIND_CONSTANT(HEADSHOT_EVENT_CAMERA_CLOSED);
    BIND_CONSTANT(HEADSHOT_EVENT_CAMERAS);
    BIND_CONSTANT(HEADSHOT_EVENT_CENTRE_TAKEN);
    BIND_CONSTANT(HEADSHOT_EVENT_CENTRE_MISSED);
    BIND_CONSTANT(HEADSHOT_EVENT_CENTRE_SET);
    BIND_CONSTANT(HEADSHOT_EVENT_CENTRE_REFUSED);
    BIND_CONSTANT(HEADSHOT_EVENT_ERROR);
    BIND_CONSTANT(HEADSHOT_EVENT_FAILED);
    BIND_CONSTANT(HEADSHOT_EVENT_EVENTS_DROPPED);
    BIND_CONSTANT(HEADSHOT_EVENT_SOURCE);
    BIND_CONSTANT(HEADSHOT_EVENT_CENTRE_LEVELLED);
    BIND_CONSTANT(HEADSHOT_EVENT_RECENTER_EXTERNAL);
    BIND_CONSTANT(HEADSHOT_SOURCE_WEBCAM);
    BIND_CONSTANT(HEADSHOT_SOURCE_OPENTRACK);
    BIND_CONSTANT(HEADSHOT_SOURCE_OPENTRACK_REMOTE);
    BIND_CONSTANT(HEADSHOT_ERR_CAMERA_TEXT);
}
