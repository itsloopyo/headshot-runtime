// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

#include "HeadshotSession.h"

#include "HeadshotLibrary.h"
#include "HeadshotSubsystem.h"

namespace
{
FHeadshotPose ToPose(const headshot_pose& P)
{
	FHeadshotPose Pose;
	Pose.X = P.x;
	Pose.Y = P.y;
	Pose.Z = P.z;
	Pose.Yaw = P.yaw;
	Pose.Pitch = P.pitch;
	Pose.Roll = P.roll;
	Pose.bRecentered = P.recentered != 0;
	Pose.CaptureNs = P.capture_ns;
	return Pose;
}
}

bool FHeadshotSession::Available(FString& OutWhy)
{
	return FHeadshotLibrary::Get(OutWhy) != nullptr;
}

int64 FHeadshotSession::NowNs()
{
	FString Why;
	const FHeadshotLibrary* L = FHeadshotLibrary::Get(Why);
	// (Fatal, not checkf: a shipping build compiles checkf out and would read through null.)
	if (!L) UE_LOG(LogHeadshot, Fatal, TEXT("headshot_engine is not loaded: %s"), *Why);
	return L->now_ns();
}

FString FHeadshotSession::Version()
{
	FString Why;
	const FHeadshotLibrary* L = FHeadshotLibrary::Get(Why);
	if (!L) UE_LOG(LogHeadshot, Fatal, TEXT("headshot_engine is not loaded: %s"), *Why);
	char Buffer[64];
	L->version(Buffer, sizeof Buffer);
	return UTF8_TO_TCHAR(Buffer);
}

int32 FHeadshotSession::Done(int32 Code)
{
	if (Code < 0) Error = Library->LastError();
	return Code;
}

bool FHeadshotSession::Ready()
{
	if (Session) return true;
	Error = TEXT("the session is not open");
	return false;
}

int32 FHeadshotSession::Open(double FovDeg, int32 Backend, bool bNormalPriority, int32 PoseReads, int32 CameraTilt)
{
	if (!Library)
	{
		Library = FHeadshotLibrary::Get(Error);
		if (!Library) return ErrNotOpen;
	}
	if (Session)
	{
		Error = TEXT("the session is open already");
		return HEADSHOT_ERR_STATE;
	}
	const FTCHARToUTF8 Models(*FHeadshotLibrary::ModelsFolder());
	headshot_config Config{};
	Config.size = sizeof Config;
	Config.backend = Backend;
	Config.models_dir = Models.Get();
	// (Null: ONNX Runtime from beside headshot_engine, where the plugin stages it.)
	Config.onnxruntime_path = nullptr;
	Config.fov_deg = FovDeg;
	Config.normal_priority = bNormalPriority ? 1 : 0;
	Config.pose_reads = PoseReads;
	Config.camera_tilt = CameraTilt;
	return Done(Library->session_new(&Config, &Session));
}

void FHeadshotSession::Close()
{
	if (Session) Library->session_free(Session);
	Session = nullptr;
}

int32 FHeadshotSession::Poll(FHeadshotPoll& Out)
{
	if (!Ready()) return ErrNotOpen;
	headshot_poll P{};
	P.size = sizeof P;
	P.pose.size = sizeof P.pose;
	const int32 Code = Done(Library->session_poll(Session, &P));
	if (Code < 0) return Code;
	Out.State = P.state;
	Out.bTracking = P.tracking != 0;
	Out.bHasPose = P.has_pose != 0;
	Out.Pose = ToPose(P.pose);
	Out.FramesRead = P.frames_read;
	Out.Poses = P.poses;
	Out.RateHz = P.rate_hz;
	Out.CameraHz = P.camera_hz;
	Out.LateFrames = P.late_frames;
	Out.LatePoses = P.late_poses;
	Out.LockOn = P.lock_on;
	return Code;
}

int32 FHeadshotSession::PoseAt(int64 Now, FHeadshotPose& Out)
{
	if (!Ready()) return ErrNotOpen;
	headshot_pose P{};
	P.size = sizeof P;
	const int32 Code = Done(Library->session_pose_at(Session, Now, &P));
	if (Code == 1) Out = ToPose(P);
	return Code;
}

int32 FHeadshotSession::NextEvent(FHeadshotEvent& Out)
{
	if (!Ready()) return ErrNotOpen;
	if (Message.Num() == 0) Message.SetNumZeroed(4096);
	headshot_event E{};
	E.size = sizeof E;
	const int32 Code = Done(Library->session_next_event(Session, &E, Message.GetData(), Message.Num()));
	if (Code != 1) return Code;
	Out.Type = E.type;
	Out.Message = UTF8_TO_TCHAR(Message.GetData());
	// (A message the buffer could not hold is cut: say so.)
	if (E.message_len >= uint32(Message.Num())) Out.Message += TEXT("\u2026");
	Out.Width = E.width;
	Out.Height = E.height;
	Out.Fps = E.fps;
	Out.Count = E.count;
	return Code;
}

int32 FHeadshotSession::ListCameras()
{
	return Ready() ? Done(Library->session_list_cameras(Session)) : ErrNotOpen;
}

int32 FHeadshotSession::Cameras(TArray<FHeadshotCamera>& Out)
{
	if (!Ready()) return ErrNotOpen;
	const int32 Count = Done(Library->session_camera_count(Session));
	if (Count < 0) return Count;
	TArray<FHeadshotCamera> All;
	for (int32 I = 0; I < Count; ++I)
	{
		char Id[1024], Label[1024];
		const int32 Code = Done(Library->session_camera_at(Session, uint32_t(I), Id, sizeof Id, Label, sizeof Label));
		if (Code < 0) return Code;
		FHeadshotCamera Camera;
		Camera.Id = UTF8_TO_TCHAR(Id);
		Camera.Label = UTF8_TO_TCHAR(Label);
		All.Add(Camera);
	}
	Out = MoveTemp(All);
	return Count;
}

int32 FHeadshotSession::Camera(FHeadshotCamera& Out)
{
	if (!Ready()) return ErrNotOpen;
	char Id[1024], Label[1024];
	const int32 Code = Done(Library->session_camera(Session, Id, sizeof Id, Label, sizeof Label));
	if (Code < 0) return Code;
	Out.Id = UTF8_TO_TCHAR(Id);
	Out.Label = UTF8_TO_TCHAR(Label);
	return Code;
}

int32 FHeadshotSession::Start(const FString& CameraId)
{
	if (!Ready()) return ErrNotOpen;
	const FTCHARToUTF8 Id(*CameraId);
	return Done(Library->session_start(Session, CameraId.IsEmpty() ? nullptr : Id.Get()));
}

int32 FHeadshotSession::Stop()
{
	return Ready() ? Done(Library->session_stop(Session)) : ErrNotOpen;
}

int32 FHeadshotSession::PushFrame(const uint8* Luma, int32 Stride, int32 Width, int32 Height, int64 CaptureNs)
{
	if (!Ready()) return ErrNotOpen;
	if (Stride < Width || Width <= 0 || Height <= 0)
	{
		Error = FString::Printf(TEXT("a %dx%d frame with a stride of %d is not valid: width and height must be over 0, and the stride at least the width"), Width, Height, Stride);
		return HEADSHOT_ERR_ARGUMENT;
	}
	return Done(Library->session_push_frame(Session, Luma, size_t(Stride), uint32_t(Width), uint32_t(Height), CaptureNs));
}

int32 FHeadshotSession::Recenter()
{
	return Ready() ? Done(Library->session_recenter(Session)) : ErrNotOpen;
}

int32 FHeadshotSession::SetFov(double FovDeg)
{
	return Ready() ? Done(Library->session_set_fov(Session, FovDeg)) : ErrNotOpen;
}

int32 FHeadshotSession::SetSmoothing(const FString& Filter, double Amount, double HeadlockMoves, double AfterHeadlock, const FString& AfterHeadlockFilter)
{
	if (!Ready()) return ErrNotOpen;
	const FTCHARToUTF8 F(*Filter);
	const FTCHARToUTF8 After(*AfterHeadlockFilter);
	return Done(Library->session_set_smoothing(Session, F.Get(), Amount, HeadlockMoves, AfterHeadlock, AfterHeadlockFilter.IsEmpty() ? nullptr : After.Get()));
}

int32 FHeadshotSession::SetCentre(const FString& Kept)
{
	if (!Ready()) return ErrNotOpen;
	const FTCHARToUTF8 K(*Kept);
	return Done(Library->session_set_centre(Session, K.Get()));
}

int32 FHeadshotSession::Kept(FString& Out)
{
	if (!Ready()) return ErrNotOpen;
	char Buffer[4096];
	const int32 Length = Done(Library->session_kept(Session, Buffer, sizeof Buffer));
	if (Length < 0) return Length;
	if (Length >= int32(sizeof Buffer))
	{
		Error = TEXT("the kept centre is longer than this plugin reads");
		return HEADSHOT_ERR_SIZE;
	}
	// (Nothing is written when no centre has been taken.)
	Out = Length > 0 ? FString(UTF8_TO_TCHAR(Buffer)) : FString();
	return Length;
}

int32 FHeadshotSession::SetOpenTrackPort(int32 Port)
{
	return Ready() ? Done(Library->session_set_opentrack_port(Session, Port)) : ErrNotOpen;
}

int32 FHeadshotSession::SetOpenTrackLocalOnly(bool bLocalOnly)
{
	return Ready() ? Done(Library->session_set_opentrack_local_only(Session, bLocalOnly ? 1 : 0)) : ErrNotOpen;
}

int32 FHeadshotSession::SetResponse(int32 Axis, double Sensitivity, bool bLinked, const TArray<FVector2D>& Pos, const TArray<FVector2D>& Neg)
{
	if (!Ready()) return ErrNotOpen;
	const auto Doubles = [](const TArray<FVector2D>& Points)
	{
		TArray<double> All;
		for (const FVector2D& Point : Points)
		{
			All.Add(Point.X);
			All.Add(Point.Y);
		}
		return All;
	};
	const TArray<double> P = Doubles(Pos), N = Doubles(Neg);
	return Done(Library->session_set_response(Session, Axis, Sensitivity, bLinked ? 1 : 0, P.GetData(), uint32(Pos.Num()), N.GetData(), uint32(Neg.Num())));
}

int32 FHeadshotSession::SetResponsePreset(const FString& Preset)
{
	if (!Ready()) return ErrNotOpen;
	const FTCHARToUTF8 P(*Preset);
	return Done(Library->session_set_response_preset(Session, P.Get()));
}

int32 FHeadshotSession::SetOpenTrackResponse(bool bOn)
{
	return Ready() ? Done(Library->session_set_opentrack_response(Session, bOn ? 1 : 0)) : ErrNotOpen;
}

int32 FHeadshotSession::Source()
{
	return Ready() ? Done(Library->session_source(Session)) : ErrNotOpen;
}
