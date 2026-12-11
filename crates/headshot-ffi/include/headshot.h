// SPDX-License-Identifier: MIT
// Copyright (c) 2026 itsloopyo

// The Headshot tracker's output for ARKit's face tracking (crates/headshot-ffi), two ways.
//
// headshot_arkit_*, for a device on a stand: the head relative to a centre the player is
// guided to hold still for, smoothed.
//
// headshot_handheld_*, further down, for a device held in the hands: the head in the frame of
// the screen, relative to a centre taken when it holds still or at a recenter, not smoothed.
//
// On a stand, each tracked frame: headshot_arkit_set_device with the frame's camera transform, then
// headshot_arkit_step with the face anchor's pose (headshot_arkit_face_pose of its
// transform). A frame with no tracked face is not stepped.
//
// A handle is used from one thread at a time, and is never null: it is one its _new gave that
// its _free has not had back. The _free functions also take NULL, and do nothing with it. Times are nanoseconds on one steady clock (now)
// and of the frame's capture (capture); the two clocks need not be the same one.

#ifndef HEADSHOT_H
#define HEADSHOT_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// The filter: each follows one knob, 0 for no smoothing at all to 1 for the heaviest. Headlock
// holds a still head and an axis the head is not moving, and runs One Euro or Accela after it
// (HeadshotSmoothing).
#define HEADSHOT_ENGINE_ACCELA 1
#define HEADSHOT_ENGINE_ONE_EURO 2
#define HEADSHOT_ENGINE_HEADLOCK 3
// The old name of HEADSHOT_ENGINE_HEADLOCK, deprecated.
#define HEADSHOT_ENGINE_HOLD HEADSHOT_ENGINE_HEADLOCK

// Why a recenter was asked for.
#define HEADSHOT_REASON_NONE 0
#define HEADSHOT_REASON_MANUAL 1
#define HEADSHOT_REASON_TRACKING_START 2
#define HEADSHOT_REASON_APP_FOREGROUND 3
#define HEADSHOT_REASON_ROTATION 4
#define HEADSHOT_REASON_DEVICE_MOVED 5
#define HEADSHOT_REASON_FACE_REACQUIRED 6
#define HEADSHOT_REASON_HEADPHONES_CHANGED 7

// Whether a step took a centre. Silently: a session's first frame, which the player is not
// told of. For a reason: the recenter that was pending, which the player and the game are.
#define HEADSHOT_TAKEN_NO 0
#define HEADSHOT_TAKEN_SILENTLY 1
#define HEADSHOT_TAKEN_FOR_REASON 2

// A head on OpenTrack's axes: x, y and z in centimetres, yaw, pitch and roll in degrees, and
// the rotation as a quaternion.
typedef struct HeadshotPose {
    double x, y, z;
    double yaw, pitch, roll;
    float qw, qx, qy, qz;
} HeadshotPose;

typedef struct HeadshotArkitStep {
    HeadshotPose pose;
    // A HEADSHOT_TAKEN value, and with HEADSHOT_TAKEN_FOR_REASON its HEADSHOT_REASON.
    int32_t taken;
    int32_t taken_reason;
    // The recenter now waiting on a still head, for which the app shows a prompt to hold
    // still, or HEADSHOT_REASON_NONE.
    int32_t pending;
} HeadshotArkitStep;

// Each filter's numbers, where an app sets them by hand and not by the knob: Accela's
// deadzones (degrees, centimetres) and smoothing, One Euro's least cutoffs (Hz) and betas, and
// how far One Euro's output is led (milliseconds).
typedef struct HeadshotArkitFilters {
    double accela_rotation_deadzone;
    double accela_position_deadzone;
    double accela_rotation_smoothing;
    double accela_position_smoothing;
    double one_euro_rot_min_cutoff;
    double one_euro_rot_beta;
    double one_euro_pos_min_cutoff;
    double one_euro_pos_beta;
    double one_euro_lead_ms;
} HeadshotArkitFilters;

// Every smoothing setting at once: the filter (a HEADSHOT_ENGINE value) and its knob, and for
// Headlock how firmly it holds an axis the head is not moving while it moves another, the filter
// run after it (HEADSHOT_ENGINE_ONE_EURO or HEADSHOT_ENGINE_ACCELA) and that filter's knob, 0
// for none. Knobs run from 0 to 1.
typedef struct HeadshotSmoothing {
    int32_t engine;
    double knob;
    double moves;
    int32_t after_engine;
    double after_headlock;
} HeadshotSmoothing;

typedef struct HeadshotArkit HeadshotArkit;

// An output for a session about to start: its first tracked frame is taken as the centre,
// and a recenter is asked for a second and a half in. Null for an engine that is not a
// HEADSHOT_ENGINE value or a knob that is not finite. Headlock's other settings are the runtime's
// (headshot_default_smoothing).
HeadshotArkit *headshot_arkit_new(int32_t engine, double knob);
void headshot_arkit_free(HeadshotArkit *handle);

// False, with nothing changed, for an engine that is not a HEADSHOT_ENGINE value or a knob that
// is not finite. Headlock's other settings go back to the runtime's.
bool headshot_arkit_set_smoothing(HeadshotArkit *handle, int32_t engine, double knob);

// Every smoothing setting at once. False, with nothing changed, for an engine that is not a
// HEADSHOT_ENGINE value, a filter after Headlock that is not One Euro or Accela, or a knob, moves or
// after_headlock that is not from 0 to 1.
bool headshot_arkit_set_all_smoothing(HeadshotArkit *handle, const HeadshotSmoothing *smoothing);

// As headshot_arkit_set_smoothing, with Accela's and One Euro's numbers as given. The knob still
// says whether there is any smoothing: at 0 the pose is as read. False, with nothing changed, for
// an engine that is not HEADSHOT_ENGINE_ACCELA or HEADSHOT_ENGINE_ONE_EURO, a knob that is not finite, a filter number that is
// not finite and 0 or more, or a One Euro min cutoff and beta both 0 (a filter that never moves).
bool headshot_arkit_set_filters(HeadshotArkit *handle, int32_t engine, double knob, const HeadshotArkitFilters *filters);

// The runtime's smoothing, what a handle runs until told otherwise, written to `out`: for an app
// that has set none. headshot_arkit_new(out->engine, out->knob) runs it.
void headshot_default_smoothing(HeadshotSmoothing *out);

// The name an app shows its user for a HEADSHOT_ENGINE value ("Headlock"), or null for any other
// number. The string is the library's own and is not freed.
const char *headshot_engine_label(int32_t engine);

// Each filter's numbers as `knob` sets them, written to `out`, with the runtime's lead for One
// Euro: for an app that shows them to be set by hand. `vision` for Apple Vision's poses on a
// device with no TrueDepth camera, which are smoothed more. False, with `out` untouched, for a
// knob that is not finite.
bool headshot_arkit_filters_for(double knob, bool vision, HeadshotArkitFilters *out);

// The next tracked frame is taken as the centre, silently, with nothing else changed: for
// tracking started on a session already running.
void headshot_arkit_take_next_frame(HeadshotArkit *handle);

// Whether a session asks for its own recenter. On unless turned off.
void headshot_arkit_set_session_start_recenter(HeadshotArkit *handle, bool on);

// ARKit's session was run again with its tracking reset, so its world frame is a new one: the
// centre goes, and the next tracked frame is taken as one. A recenter pending stays pending.
void headshot_arkit_session_reset(HeadshotArkit *handle);

// Asks for a recenter, in place of any pending. False, with nothing asked, for a reason that
// is not a HEADSHOT_REASON value other than HEADSHOT_REASON_NONE.
bool headshot_arkit_recenter(HeadshotArkit *handle, int32_t reason, int64_t now_ns);

// The screen turned to another orientation: the smoothing starts again and a recenter is
// asked for, with HEADSHOT_REASON_ROTATION.
void headshot_arkit_turned(HeadshotArkit *handle, int64_t now_ns);

// The recenter now waiting on a still head, or HEADSHOT_REASON_NONE.
int32_t headshot_arkit_pending(const HeadshotArkit *handle);

// Where the camera is: ARFrame.camera.transform, 16 floats by columns. A transform that is
// not finite changes nothing.
void headshot_arkit_set_device(HeadshotArkit *handle, const float *camera_transform);

// The camera's up, for raw poses whose frame's y is not the vertical: three doubles in the axes
// of the raw pose's x, y and z (made unit here), or null for a frame whose y is the vertical.
// headshot_arkit_face_pose gives poses in ARKit's world turned half a turn about y, whose y is
// the vertical with the session's default world alignment (gravity): that is the default, and
// such poses need no call. A pose read in the camera's own frame does: give the device's up
// in that frame, from its gravity sensor, as often as it changes. The pose is then read about
// that up: a turn about it is yaw alone, however the camera is tipped. From the next step on,
// with the centre held and each one after. False, with nothing changed, for numbers that are
// not finite or all 0.
bool headshot_arkit_set_camera_up(HeadshotArkit *handle, const double *up);

// A face anchor's transform (ARFaceAnchor.transform, 16 floats by columns) as a head on
// OpenTrack's axes. Its yaw, pitch and roll are left at zero: headshot_arkit_step reads the
// position and the quaternion.
HeadshotPose headshot_arkit_face_pose(const float *face_transform);

// One tracked frame: the head relative to the centre, smoothed, and what became of the
// centre on it. A head with a number that is not finite is handed back as it is, with no
// centre taken, and neither the centre nor the filters take it.
HeadshotArkitStep headshot_arkit_step(HeadshotArkit *handle, const HeadshotPose *raw, int64_t capture_ns, int64_t now_ns);

// Whether the poses are from Apple's Vision face landmarks in place of ARKit's: about 30 a
// second, with jumps between detections. On, a second average with a 55 ms time constant
// follows the first. It starts again when a centre is taken or the screen turns, and is
// skipped with the knob at 0. Off by default.
void headshot_arkit_set_vision_average(HeadshotArkit *handle, bool on);

// Headphones that track the head (CMHeadphoneMotionManager) lined up with ARKit's face on a
// stand, so that their turn can stand in for ARKit's: camera = A * headphones * B, with A
// the offset between their worlds and B how they sit on the head, both fitted over the last
// pairs of readings while ARKit's face is within 0.7 radians of no turn at all (facing where
// it faced as the session began) and the headphones turn less than 0.012 radians a frame.
// Before the first fit the headphones are put on OpenTrack's axes as they are. (In the hands,
// where the device moves in the headphones' world, headshot_handheld_* lines them up from one
// pair instead, by the same code.) Quaternions are x, y, z, w, as simd_quatf and CMQuaternion
// hold them.
typedef struct HeadshotHeadphones HeadshotHeadphones;

HeadshotHeadphones *headshot_headphones_new(void);
void headshot_headphones_free(HeadshotHeadphones *handle);

// Forgets everything, for headphones put on afresh.
void headshot_headphones_reset(HeadshotHeadphones *handle);

// Forgets the line-up, for an ARKit session run with .resetTracking, and keeps the
// headphones' last reading.
void headshot_headphones_camera_restarted(HeadshotHeadphones *handle);

// One frame's pair: ARKit's face (headshot_arkit_face_pose's quaternion) and the headphones'
// attitude (CMAttitude.quaternion), kept for the fit when it can be trusted.
void headshot_headphones_add(HeadshotHeadphones *handle, const float *camera_xyzw, const double *attitude_xyzw);

// The headphones' attitude lined up with ARKit's face on OpenTrack's axes, written to out_xyzw.
void headshot_headphones_correct(const HeadshotHeadphones *handle, const double *attitude_xyzw, float *out_xyzw);

// In the hands.

// What became of the centre on a frame. Taken: this frame is the centre now, and
// headshot_handheld_kept gives it to keep. Missed: a recenter found no face in a quarter of a
// second and was dropped; one asked for by a turned window drops the centre with it.
#define HEADSHOT_CENTRE_KEPT 0
#define HEADSHOT_CENTRE_TAKEN 1
#define HEADSHOT_CENTRE_MISSED 2

typedef struct HeadshotHandheldStep {
    // The head relative to the centre, where has_pose: there is none without a face, or before
    // the first centre. x is positive to the head's left, y up, z back from the screen; yaw is
    // positive turning right, pitch up, roll the top of the head to its left.
    HeadshotPose pose;
    bool has_pose;
    // The first pose since a centre was taken or restored: the smoothing starts again.
    bool recentered;
    // The pose's turn is the headphones'.
    bool from_headphones;
    // A HEADSHOT_CENTRE value.
    int32_t centre;
} HeadshotHandheldStep;

typedef struct HeadshotHandheld HeadshotHandheld;

// A session with no centre: one is taken once the head has held still for 1.2 seconds, as
// judged over the 0.3 before, so about a second and a half in.
HeadshotHandheld *headshot_handheld_new(void);
void headshot_handheld_free(HeadshotHandheld *handle);

// The next frame with a face is the centre. A frame with no face more than a quarter of a
// second after this drops it.
void headshot_handheld_recenter(HeadshotHandheld *handle, int64_t now_ns);

// The window turned to another orientation: with a centre held, a recenter is asked for. If it
// finds no face in time the centre goes too, and a new one is taken once the head holds still.
void headshot_handheld_turned(HeadshotHandheld *handle, int64_t now_ns);

// Goes on from a centre kept from another session. False, with nothing changed, for a string
// that is not "arkit:" and 16 finite numbers, whose rotation part is not a rotation, or that is
// more than 100 m from the camera.
bool headshot_handheld_restore(HeadshotHandheld *handle, const char *kept);

// The length of the centre as a string, which is written to out with a zero byte after it if
// capacity holds both. Zero with no centre. 1024 bytes hold any.
size_t headshot_handheld_kept(const HeadshotHandheld *handle, char *out, size_t capacity);

// How near the first centre is, for a lock-on prompt: 0 with no face or one moving, up towards 1
// while the head is still, and 1 once there is a centre.
double headshot_handheld_lock_on(const HeadshotHandheld *handle);

// The camera's up in the frame of the head given to headshot_handheld_step: three doubles in
// the axes of ARCamera.viewMatrix(for:) (made unit here), which is that matrix's column 1 (its
// x, y and z) with the session's default world alignment (gravity). Null for a camera taken as
// level, the default. With it, the head's turn and leans since the centre are read in the
// head's frame at the centre swung level, so a turn about the vertical is yaw alone. Give it
// each frame, as the device moves in the hands. ARKit's turn and the leans are read by the up
// given last, from the next step on. Headphones' turn is read about their own world from when
// they were lined up with ARKit's (at the centre, or on the first face after they came), so it
// is levelled by the up given then; headphones lined up with no up given are read unlevelled.
// False, with nothing changed, for numbers that are not finite or all 0.
bool headshot_handheld_set_camera_up(HeadshotHandheld *handle, const double *up);

// The headphones' attitude now (CMAttitude.quaternion as x, y, z, w), or null when they are
// gone. An attitude with a number that is not finite is not taken.
void headshot_handheld_set_headphones(HeadshotHandheld *handle, const double *attitude_xyzw);

// One frame. head is the face anchor seen through the camera's view matrix for the window's
// orientation (ARCamera.viewMatrix(for:) times ARFaceAnchor.transform, 16 floats by columns),
// or null with no tracked face; a head that is not finite counts as none. headphones_fresh says the attitude last given is new enough
// to take the head's turn from.
HeadshotHandheldStep headshot_handheld_step(HeadshotHandheld *handle, const float *head, int64_t capture_ns, int64_t now_ns, bool headphones_fresh);

#ifdef __cplusplus
}
#endif

#endif
