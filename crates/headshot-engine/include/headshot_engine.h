// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// Headshot head tracking inside a game's own process, for engine plugins (Unity, Unreal, Godot)
// and any program that can call C. One shared library (headshot_engine.dll, libheadshot_engine.so,
// libheadshot_engine.dylib) beside ONNX Runtime's, which it loads from the path it is given or, for
// none, from beside itself. On iOS it is HeadshotEngine.framework and reads on Core ML, with no ONNX Runtime.
//
// The rules:
// - No call waits. Loading the nets, opening the camera (on macOS and iOS the player may be looking at the
//   system's question) and listing the cameras run on the session's own thread; the game polls.
// - Nothing calls back into the game. Poll from the game's thread once a frame.
// - Every struct starts with `size`, which the caller sets to sizeof the struct it was built
//   with. The library reads or writes no more than that, and a later ABI adds fields only at the
//   end of headshot_config, headshot_poll and headshot_event. headshot_pose never grows (it sits
//   inside headshot_poll): what a pose lacks would come in a struct of its own.
// - A call that fails returns a negative HEADSHOT_ERR_ code, and headshot_engine_last_error gives
//   the message on the same thread. What fails later, on the session's thread, comes as an event.
// - One session at a time in a process: the camera and ONNX Runtime are the process's.
// - A session freed while its thread is still busy (loading, or opening the camera) is let go
//   at once; whatever its thread finishes afterwards is dropped, the camera closed.
// - Once a session has been made, the library stays loaded until the process ends: its threads,
//   and ONNX Runtime's, run its code after free returns. Never unload it.
// - Strings are UTF-8. Strings out are copied into the caller's buffer, NUL-terminated and cut at
//   a character's end when the buffer is short. A call that gives one string returns its full
//   length in bytes; one that gives a camera's id and name refuses a buffer too short for either.

#ifndef HEADSHOT_ENGINE_H
#define HEADSHOT_ENGINE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// The ABI this header describes. A plugin checks headshot_engine_abi_version() against it once
// it has loaded the library, and refuses to run on any other.
#define HEADSHOT_ENGINE_ABI_VERSION 1

#define HEADSHOT_OK 0
#define HEADSHOT_ERR_NULL (-1)      // a handle or pointer that was NULL
#define HEADSHOT_ERR_SIZE (-2)      // a struct smaller than this ABI's, or a buffer too short for a camera's id or name
#define HEADSHOT_ERR_ARGUMENT (-3)  // a value out of range, a name the library does not know, text that is not UTF-8
#define HEADSHOT_ERR_STATE (-4)     // not now: the session is in a state that does not take this call
#define HEADSHOT_ERR_BUSY (-5)      // another session is open in this process
#define HEADSHOT_ERR_INTERNAL (-6)  // the library failed in a way it should not have; the message says how
#define HEADSHOT_ERR_CAMERA_TEXT (-7) // macOS, iOS: the app's Info.plist has no NSCameraUsageDescription

// headshot_poll.state
#define HEADSHOT_STATE_LOADING 0   // the nets are loading
#define HEADSHOT_STATE_READY 1     // loaded, no camera open: start it, or push frames
#define HEADSHOT_STATE_STARTING 2  // the camera is being opened
#define HEADSHOT_STATE_STARTED 3   // the camera is open and its frames are read
#define HEADSHOT_STATE_FAILED 4    // the session ended with an error (see the HEADSHOT_EVENT_FAILED event)

// headshot_config.backend: where the nets read. Core ML's on macOS (each net on ONNX Runtime's CPU
// where its Core ML model does not load). On iOS Core ML's only: a net that does not load there, or cannot
// be read there even on the CPU, ends the session (HEADSHOT_EVENT_FAILED), and ONNX_RUNTIME is refused.
// Elsewhere every value is ONNX Runtime's CPU.
#define HEADSHOT_BACKEND_DEFAULT 0      // the Neural Engine on macOS and iOS
#define HEADSHOT_BACKEND_NEURAL_ENGINE 1
#define HEADSHOT_BACKEND_GPU 2
#define HEADSHOT_BACKEND_ALL 3
#define HEADSHOT_BACKEND_COREML_CPU 4
#define HEADSHOT_BACKEND_ONNX_RUNTIME 5

// headshot_config.pose_reads: how many of the pose net's reads a tracked frame takes.
#define HEADSHOT_POSE_READS_DEFAULT 0  // four
#define HEADSHOT_POSE_READS_ALL 1
#define HEADSHOT_POSE_READS_SPREAD 2
#define HEADSHOT_POSE_READS_FOUR 3
#define HEADSHOT_POSE_READS_ONE 4

// headshot_config.camera_tilt: whether the camera's tilt is measured from its first frames and again at each recenter (with
// the net in geocalib/ under models_dir) and the centre levelled by it, so a lean toward the screen reads
// as forward with the camera pitched. (Turns are read in the head's own frame, tilt or not.) A config from before the field was added reads it as DEFAULT.
// On iOS there is no net: the tilt is the front camera's, from the device's gravity (Core Motion), held upright or on
// its side. It is levelled once the device has been held still for a second after the camera starts, again each time
// the frames turn and at each recenter, and again when the device is held still tipped more than 10 degrees from where it was levelled.
// Lying flat, it is levelled once it has been held upright or on its side since the camera started. HEADSHOT_EVENT_ERROR
// says why it is not levelled: for frames pushed in or a camera other than the front one (never levelled), when no
// gravity reading comes within 2 s of the camera starting (not levelled until the next start), and when none has been
// still enough to level by for 5 s (told once for each start and each turn of the frames; levelled when one is).
// Tracking goes on either way.
#define HEADSHOT_CAMERA_TILT_DEFAULT 0  // measured
#define HEADSHOT_CAMERA_TILT_ON 1
#define HEADSHOT_CAMERA_TILT_OFF 2

// headshot_session_fov: where the field of view is from.
#define HEADSHOT_FOV_UNKNOWN 0   // no frame has been read yet
#define HEADSHOT_FOV_ASKED 1     // headshot_config.fov_deg or headshot_session_set_fov
#define HEADSHOT_FOV_LISTED 2    // the camera's maker lists it
#define HEADSHOT_FOV_MEASURED 3  // measured with the camera's tilt, or given with headshot_session_set_measured_fov
#define HEADSHOT_FOV_DEFAULT 4   // nothing is known of the camera

// headshot_event.type. The message, where there is one, is what happened in words.
#define HEADSHOT_EVENT_READY 1           // the nets are loaded
#define HEADSHOT_EVENT_STARTED 2         // the camera opened: width, height, fps (on iOS the size before its frames are turned upright); message: its name
#define HEADSHOT_EVENT_START_FAILED 3    // message: why
#define HEADSHOT_EVENT_ENDED 4           // the camera stopped giving frames; message: why
#define HEADSHOT_EVENT_CAMERA_CLOSED 5   // the camera was closed as headshot_session_stop asked
#define HEADSHOT_EVENT_CAMERAS 6         // the list asked for is ready (headshot_session_camera_count); message: why not, if it failed
#define HEADSHOT_EVENT_CENTRE_TAKEN 7    // a centre was taken: headshot_session_kept gives it to keep
#define HEADSHOT_EVENT_CENTRE_MISSED 8   // a recenter found no head within a quarter of a second, or no frame came within 2.5 s
#define HEADSHOT_EVENT_CENTRE_SET 9      // a kept centre was taken up
#define HEADSHOT_EVENT_CENTRE_REFUSED 10 // a kept centre was refused (another field of view, or an older version); message: why
#define HEADSHOT_EVENT_ERROR 11          // something asked could not be done; message: why
#define HEADSHOT_EVENT_FAILED 12         // the session ended with an error; message: why
#define HEADSHOT_EVENT_EVENTS_DROPPED 13 // the queue was full: count events were dropped, oldest first
#define HEADSHOT_EVENT_SOURCE 14         // the poses come from elsewhere now: count is the HEADSHOT_SOURCE_; message: why
#define HEADSHOT_EVENT_CENTRE_LEVELLED 15 // the centre was levelled by the camera's tilt (headshot_config.camera_tilt):
                                          // headshot_session_kept gives it to keep in place of the one kept before.
                                          // Also when headshot_session_set_fov set the field of view in use, found
                                          // until then, or 0 again, and the centre stood: keep it under the new value
#define HEADSHOT_EVENT_RECENTER_EXTERNAL 16 // a recenter was asked while an OpenTrack sender is followed, and nothing
                                            // was done: the sender owns its centre. message: words to show the player

// Where the poses come from (headshot_session_source).
#define HEADSHOT_SOURCE_WEBCAM 0           // the session's camera, or frames pushed in
#define HEADSHOT_SOURCE_OPENTRACK 1        // an OpenTrack sender on this machine
#define HEADSHOT_SOURCE_OPENTRACK_REMOTE 2 // an OpenTrack sender on another machine

// An axis, for headshot_session_set_response.
#define HEADSHOT_AXIS_YAW 0
#define HEADSHOT_AXIS_PITCH 1
#define HEADSHOT_AXIS_ROLL 2
#define HEADSHOT_AXIS_X 3
#define HEADSHOT_AXIS_Y 4
#define HEADSHOT_AXIS_Z 5

typedef struct headshot_session headshot_session;

typedef struct headshot_config {
    uint32_t size;
    int32_t backend;              // HEADSHOT_BACKEND_
    const char *models_dir;       // the ONNX models: the folder holding headshot/ and geocalib/ (on iOS the Core ML
                                  // models in headshot/, as coreml_dir: never NULL)
    const char *coreml_dir;       // macOS, iOS: the Core ML models; NULL for models_dir
    const char *onnxruntime_path; // ONNX Runtime's shared library (1.22 or later); NULL for the one beside
                                  // this library, under Microsoft's name for it (onnxruntime.dll,
                                  // libonnxruntime.dylib, libonnxruntime.so). NULL on iOS: any other is refused
    double fov_deg;               // the camera's diagonal field of view; 0 to find it (headshot_session_set_fov)
    int32_t normal_priority;      // 1 leaves the session's threads at normal priority; 0 puts them first
    int32_t pose_reads;           // HEADSHOT_POSE_READS_
    int32_t camera_tilt;          // HEADSHOT_CAMERA_TILT_
} headshot_config;

// A head pose relative to the centre (an OpenTrack sender's own centre while one is followed), on OpenTrack's axes, as the npm package's HeadPose: x, y
// and z are sway, heave and surge in centimetres; yaw, pitch and roll are degrees, and the same
// rotation is the quaternion (w, x, y, z). One to one with the head, unless a response is set
// (headshot_session_set_response).
typedef struct headshot_pose {
    uint32_t size;
    int32_t recentered;  // 1 for the first pose from a new centre
    double x, y, z;
    double yaw, pitch, roll;
    float qw, qx, qy, qz;
    int64_t capture_ns;  // when its frame was captured, on headshot_engine_now_ns's clock
} headshot_pose;

typedef struct headshot_poll {
    uint32_t size;
    int32_t state;            // HEADSHOT_STATE_
    int32_t tracking;         // 1 while a head is followed
    int32_t has_pose;         // 1 when the last frame read gave a pose, in pose
    headshot_pose pose;       // the last frame's pose, centred and smoothed, at its capture
    uint64_t frames_read;     // frames the tracker has read
    uint64_t poses;           // poses it has given
    float rate_hz;            // frames read over the last second
    float latency_p50_ms;     // capture to pose
    float latency_p95_ms;
    float camera_hz;          // the camera's rate; 0 before a second has gone
    uint64_t late_frames;     // frames let go as too old when they came
    uint64_t late_poses;      // poses let go as too old when read
    float lock_on;            // how near the tracker is to its first centre, for a lock-on screen: 0 with no head
                              // or one moving, up towards 1 while the head is still, and 1 once there is a centre
                              // (taken, or given with headshot_session_set_centre) or an OpenTrack sender is
                              // followed. Poses before then are the camera's view of the head: hold the game's
                              // view until it is 1
    uint32_t reserved;
} headshot_poll;

typedef struct headshot_event {
    uint32_t size;
    int32_t type;          // HEADSHOT_EVENT_
    uint32_t message_len;  // the message's full length in bytes (more than was copied when the buffer was short)
    uint32_t width;        // HEADSHOT_EVENT_STARTED
    uint32_t height;
    uint32_t reserved;
    double fps;
    uint64_t count;        // HEADSHOT_EVENT_EVENTS_DROPPED
} headshot_event;

uint32_t headshot_engine_abi_version(void);
// The runtime's version, as "major.minor.patch".
size_t headshot_engine_version(char *buf, size_t cap);
// The clock poses are stamped on (nanoseconds, monotonic).
int64_t headshot_engine_now_ns(void);
// The message for the last call that failed on this thread.
size_t headshot_engine_last_error(char *buf, size_t cap);

// A new session, loading its nets on its own thread: it is HEADSHOT_STATE_LOADING until the
// HEADSHOT_EVENT_READY event (or HEADSHOT_EVENT_FAILED).
int32_t headshot_session_new(const headshot_config *config, headshot_session **out);
// Lets the session go at once: the camera closed, the nets dropped, on its own thread.
void headshot_session_free(headshot_session *session);

int32_t headshot_session_poll(headshot_session *session, headshot_poll *out);
// The pose to draw at now_ns (headshot_engine_now_ns), carried on past the last frame at the
// head's speed and eased: 1 with a pose in out, 0 when no head is followed.
int32_t headshot_session_pose_at(headshot_session *session, int64_t now_ns, headshot_pose *out);
// The oldest event not yet taken: 1 with it in out (and its message in message), 0 when there is none.
int32_t headshot_session_next_event(headshot_session *session, headshot_event *out, char *message, size_t cap);

// Asks for the list of cameras; HEADSHOT_EVENT_CAMERAS says when it is ready. This, recenter,
// set_fov, set_measured_fov, measure_tilt, set_pushed_camera, set_smoothing and set_centre return HEADSHOT_ERR_STATE once the session has failed.
int32_t headshot_session_list_cameras(headshot_session *session);
// The cameras last listed (on Windows and Linux, in the order a start with no id tries them): their count, and each one's id and name
// (a buffer may be NULL with a cap of 0 when that string is not wanted).
int32_t headshot_session_camera_count(headshot_session *session);
int32_t headshot_session_camera_at(headshot_session *session, uint32_t index, char *id, size_t id_cap, char *label, size_t label_cap);
// The camera open now (HEADSHOT_STATE_STARTED): its id and name.
int32_t headshot_session_camera(headshot_session *session, char *id, size_t id_cap, char *label, size_t label_cap);
// On Windows and Linux, with no camera id, the real cameras are tried in the list's order (the virtual ones, NDI's
// say, only when there is no real camera): one that gives no picture within 3 s is closed for the next,
// and the last is kept.
// On iOS the default is the front camera, its frames turned upright as the device is turned. When iOS takes the camera
// from the app (as when it goes to the background) that is HEADSHOT_EVENT_ENDED: start again once it has come and the app is active.

// Opens the camera with this id, or the system's default for NULL, and starts tracking:
// HEADSHOT_EVENT_STARTED or HEADSHOT_EVENT_START_FAILED. Asked while loading, it opens once loaded.
// The state is STARTING at once (still LOADING while the nets load), and what the session
// answered once it has answered every start and stop asked.
int32_t headshot_session_start(headshot_session *session, const char *camera_id);
// Turns tracking off and closes the camera: HEADSHOT_EVENT_CAMERA_CLOSED (none when the camera was
// lost already and only tracking was on). A start not yet begun is turned down first
// (HEADSHOT_EVENT_START_FAILED); one already opening the camera opens it and it is closed. The
// state is READY at once (still LOADING while the nets load), and the session can start again.
int32_t headshot_session_stop(headshot_session *session);
// A frame from the game's own camera: height rows of width bytes of luma (the Y of YUV, or grey),
// each stride bytes after the last, captured at capture_ns (headshot_engine_now_ns). Copied
// before it returns. Only while no camera of the session's is open or asked for.
int32_t headshot_session_push_frame(headshot_session *session, const uint8_t *luma, size_t stride, uint32_t width, uint32_t height, int64_t capture_ns);
// The camera the frames pushed in come from, by its id, or by its name where that is what carries its USB ids: call it
// before that camera's first frame, and again when the frames come from another. Another camera named drops the centre;
// one given before the first is named is for that camera. A camera its maker lists is then at its listed field of view
// (headshot_session_set_fov), and the tilt is measured from its first frames. HEADSHOT_ERR_STATE while a camera of the
// session's is open or asked for.
int32_t headshot_session_set_pushed_camera(headshot_session *session, const char *camera_id);

// Makes the next tracked frame the centre, if one comes within a quarter of a second:
// HEADSHOT_EVENT_CENTRE_TAKEN or HEADSHOT_EVENT_CENTRE_MISSED. While an OpenTrack sender is
// followed it changes nothing and gives HEADSHOT_EVENT_RECENTER_EXTERNAL: the sender is recentred
// in the sender.
int32_t headshot_session_recenter(headshot_session *session);
// Measures the camera's tilt again from the next frame, as a recenter does, with the centre left as it is until then.
// Nothing with the tilt off (headshot_config.camera_tilt).
int32_t headshot_session_measure_tilt(headshot_session *session);
// The camera's diagonal field of view, over 0 and under 180 degrees, or 0 to find it. The centre goes,
// unless that is the field of view already in use (after a 0, headshot_poll.lock_on may still be 0 for a frame or two).
// Found, it is the one the camera's maker lists, for a camera whose id here carries USB ids that
// are known (Windows and Linux), or else the one measured with the camera's tilt
// (headshot_config.camera_tilt) a few seconds after it opens. It is 72 until then, and stays 72
// with the tilt off or on iOS, where gravity gives the tilt and nothing is measured: set it there.
// The centre stands as it is found, moved to it.
int32_t headshot_session_set_fov(headshot_session *session, double fov_deg);
// The field of view in use, and the one measured for the camera open or named, to keep with the game's settings for it:
// 0 with none measured. Either pointer may be NULL. Returns where the one in use is from: HEADSHOT_FOV_.
int32_t headshot_session_fov(headshot_session *session, double *fov_deg, double *measured_fov_deg);
// The field of view headshot_session_fov gave as measured for this camera in an earlier session: used where it is to be
// found and the camera's maker lists none, until this session measures it. Give it at HEADSHOT_EVENT_STARTED, or after
// headshot_session_set_pushed_camera.
int32_t headshot_session_set_measured_fov(headshot_session *session, double fov_deg);
// The smoothing: filter "off", "accela", "one-euro", "steady" or "headlock"; amount, headlock_moves and
// after_headlock from 0 to 1; after_headlock_filter "one-euro", "accela" or NULL for the default.
int32_t headshot_session_set_smoothing(headshot_session *session, const char *filter, double amount, double headlock_moves, double after_headlock, const char *after_headlock_filter);
// A centre kept from an earlier session (headshot_session_kept), taken at the field of view set
// now, or at any where it is found: HEADSHOT_EVENT_CENTRE_SET or HEADSHOT_EVENT_CENTRE_REFUSED.
int32_t headshot_session_set_centre(headshot_session *session, const char *kept);
// The response: how far the pose goes for how far the head went, the last thing done to each pose
// headshot_session_poll and headshot_session_pose_at give. Until one is set every pose is one to one.
// One axis (HEADSHOT_AXIS_): its sensitivity, 0.1 to 5, scales what its curve gives. The curve goes
// through (0, 0), at a slope of 1, and up to 5 points each way: each two doubles, the head's
// size and what that becomes at a sensitivity of 1, in degrees or centimetres, both above 0, the first growing
// from point to point and the second never falling. linked 1 uses pos both ways; 0 uses neg for values under 0. A
// side with no points (NULL and 0) is one to one. Shaped yaw and roll are held to 180 degrees, pitch to 90, a move to 100 m.
int32_t headshot_session_set_response(headshot_session *session, int32_t axis, double sensitivity, int32_t linked, const double *pos, uint32_t pos_count, const double *neg, uint32_t neg_count);
// The curves of all six axes at once: "even" (one to one), "cockpit" (28 degrees of yaw looks 100, 22 of
// pitch 60) or "look-behind" (30 of yaw looks 180, and cockpit's pitch). The sensitivities stay.
int32_t headshot_session_set_response_preset(headshot_session *session, const char *preset);
// 1: an OpenTrack sender's poses are shaped by the response too. 0, the default: they are used as the sender
// sends them, since OpenTrack has curves of its own, and with both the one is on top of the other.
int32_t headshot_session_set_opentrack_response(headshot_session *session, int32_t on);
// The centre last taken, to keep with the game's settings (per camera and field of view): its
// length, 0 before one is taken.
int32_t headshot_session_kept(headshot_session *session, char *buf, size_t cap);

// OpenTrack. While tracking is on (a start not yet stopped) the session listens on a UDP port, 4242
// unless set here, for OpenTrack's packets: six little-endian doubles, x, y, z in centimetres and
// yaw, pitch, roll in degrees. From a sender's first packet its poses are the session's, the camera
// closed, and the state STARTED; one second with none and the camera opens again
// (HEADSHOT_EVENT_SOURCE each time). A sender already sending when tracking is turned on is followed
// from its first packet read: the camera, opening by then, is let go once it opens. Its poses are
// taken as it sends them (see headshot_session_set_opentrack_response), never recentred here (see headshot_session_recenter), and get none of set_smoothing's filters:
// frame interpolation alone from this machine, cameraunlock-core's remote smoothing (0.15) from
// another. A port another program holds is tried again every half second (HEADSHOT_EVENT_ERROR says
// why it failed, once). port is 1 to 65535, or 0 to listen on none.
int32_t headshot_session_set_opentrack_port(headshot_session *session, int32_t port);
// 1: OpenTrack is listened for on 127.0.0.1 alone, so only a sender on this machine sending to
// 127.0.0.1 is heard; a program holding the port on every network is told of as an error, as with 0.
// 0, the default: on every network the machine is on, so a sender on another machine (a phone) is
// heard too.
int32_t headshot_session_set_opentrack_local_only(headshot_session *session, int32_t local_only);
// Where the poses come from now: HEADSHOT_SOURCE_.
int32_t headshot_session_source(headshot_session *session);

#ifdef __cplusplus
}
#endif

#endif
