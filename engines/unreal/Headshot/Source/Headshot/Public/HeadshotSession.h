// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// A call for each of the C API's (headshot_engine.h), for a game that wants its own handling (its pose leaves out
// the quaternion, and its poll the latency); UHeadshotSubsystem drives one. Calls return the C API's codes (HEADSHOT_OK, HEADSHOT_ERR_), and
// LastError says why the last one failed. One session at a time in a process.

#pragma once

#include "CoreMinimal.h"
#include "HeadshotTypes.h"
#include "headshot_engine.h"

struct FHeadshotLibrary;

struct HEADSHOT_API FHeadshotEvent
{
	int32 Type = 0;
	FString Message;
	uint32 Width = 0;
	uint32 Height = 0;
	double Fps = 0;
	uint64 Count = 0;
};

struct HEADSHOT_API FHeadshotPoll
{
	int32 State = HEADSHOT_STATE_LOADING;
	bool bTracking = false;
	bool bHasPose = false;
	FHeadshotPose Pose;
	uint64 FramesRead = 0;
	uint64 Poses = 0;
	float RateHz = 0;
	float CameraHz = 0;
	uint64 LateFrames = 0;
	uint64 LatePoses = 0;
	// How near the tracker is to its first centre: 0 with no head or one moving, up towards 1 while the head keeps
	// still, and exactly 1 once there is a centre, taken or given, or an OpenTrack sender is followed. Poses before
	// then are the camera's view of the head.
	float LockOn = 0;
};

class HEADSHOT_API FHeadshotSession
{
public:
	// Whether the library loads here, and why not.
	static bool Available(FString& OutWhy);
	// The library's clock, which poses' CaptureNs are on.
	static int64 NowNs();
	static FString Version();

	// Loads the nets from the plugin's models in the background (HEADSHOT_EVENT_READY when done). Fails
	// with HEADSHOT_ERR_BUSY while another session is open in the process. CameraTilt is a HEADSHOT_CAMERA_TILT_.
	int32 Open(double FovDeg = 0, int32 Backend = HEADSHOT_BACKEND_DEFAULT, bool bNormalPriority = false, int32 PoseReads = HEADSHOT_POSE_READS_DEFAULT,
		int32 CameraTilt = HEADSHOT_CAMERA_TILT_DEFAULT);
	void Close();
	bool IsOpen() const { return Session != nullptr; }
	~FHeadshotSession() { Close(); }

	FHeadshotSession() = default;
	FHeadshotSession(const FHeadshotSession&) = delete;
	FHeadshotSession& operator=(const FHeadshotSession&) = delete;

	int32 Poll(FHeadshotPoll& Out);
	// 1 with the pose drawn for NowNs, 0 while no head is followed.
	int32 PoseAt(int64 NowNs, FHeadshotPose& Out);
	// 1 with the oldest event waiting, 0 when none waits.
	int32 NextEvent(FHeadshotEvent& Out);
	// Asks for the cameras (HEADSHOT_EVENT_CAMERAS when the list is ready, then Cameras).
	int32 ListCameras();
	int32 Cameras(TArray<FHeadshotCamera>& Out);
	// The camera open now; HEADSHOT_ERR_STATE when none is.
	int32 Camera(FHeadshotCamera& Out);
	// Opens a camera by its id, or the system's default for an empty one.
	int32 Start(const FString& CameraId);
	int32 Stop();
	int32 PushFrame(const uint8* Luma, int32 Stride, int32 Width, int32 Height, int64 CaptureNs);
	int32 Recenter();
	int32 SetFov(double FovDeg);
	// The runtime's own headlock moves and after-headlock by default (WEBCAM_SMOOTHING in crates/headshot/src/output.rs).
	int32 SetSmoothing(const FString& Filter, double Amount, double HeadlockMoves = 0.25, double AfterHeadlock = 0.35, const FString& AfterHeadlockFilter = FString());
	int32 SetCentre(const FString& Kept);
	// The centre last taken, to keep (HEADSHOT_EVENT_CENTRE_TAKEN says when there is one).
	int32 Kept(FString& Out);
	// The UDP port OpenTrack poses are listened for on while tracking is on, 1 to 65535, or 0 for none; 4242 until
	// set. From a sender's first packet its poses are the session's and the camera is let go; one second with none
	// and the camera opens again (HEADSHOT_EVENT_SOURCE each time).
	int32 SetOpenTrackPort(int32 Port);
	// True: OpenTrack is listened for on 127.0.0.1 alone, so only a sender on this machine sending to
	// 127.0.0.1 is heard. False, the default: on every network the machine is on, so a sender on another
	// machine (a phone) is heard too.
	int32 SetOpenTrackLocalOnly(bool bLocalOnly);
	// How far one axis (a HEADSHOT_AXIS_) of the pose goes for how far the head went, the last thing done to each pose;
	// one to one until set. Sensitivity, 0.1 to 5, scales what the curve gives. The curve goes through up to 5 points
	// each way, X how far the head is from the centre and Y what that becomes at a sensitivity of 1, in degrees or
	// centimetres. bLinked uses Pos both ways; a side with no points is one to one.
	int32 SetResponse(int32 Axis, double Sensitivity, bool bLinked, const TArray<FVector2D>& Pos, const TArray<FVector2D>& Neg);
	// The curves of all six axes at once: "even" (one to one), "cockpit" or "look-behind". The sensitivities stay.
	int32 SetResponsePreset(const FString& Preset);
	// True: an OpenTrack sender's poses are shaped by the response too. False, the default: they are used as the
	// sender sends them, since OpenTrack has curves of its own.
	int32 SetOpenTrackResponse(bool bOn);
	// Where the poses come from now: a HEADSHOT_SOURCE_.
	int32 Source();

	// Why the last call that failed did.
	const FString& LastError() const { return Error; }

	// A code no C API call returns, for a call on a session that is not open.
	static constexpr int32 ErrNotOpen = -100;

private:
	int32 Done(int32 Code);
	bool Ready();

	const FHeadshotLibrary* Library = nullptr;
	headshot_session* Session = nullptr;
	FString Error;
	TArray<char> Message;
};
