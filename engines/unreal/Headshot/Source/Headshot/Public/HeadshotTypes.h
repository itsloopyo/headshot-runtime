// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

#pragma once

#include "CoreMinimal.h"
#include "HeadshotTypes.generated.h"

UENUM(BlueprintType)
enum class EHeadshotStatus : uint8
{
	// The plugin's library does not load here, or an XR headset drives the view; the message says which.
	Unavailable,
	// The nets are loading.
	Loading,
	// Loaded, the camera closed.
	Off,
	// The camera is being opened (the player may be looking at the system's question).
	Starting,
	// The camera is open and no head is followed.
	NoFace,
	Tracking,
	// The camera did not open or stopped; the message says why. Stays until the next turn on or off.
	CameraLost,
	// The tracker failed and stopped; the message says why.
	Failed,
};

// Where the poses come from; the values are the C API's HEADSHOT_SOURCE_.
UENUM(BlueprintType)
enum class EHeadshotSource : uint8
{
	// The webcam.
	Webcam = 0,
	// An OpenTrack sender on this machine.
	OpenTrack = 1,
	// An OpenTrack sender on another machine.
	OpenTrackRemote = 2,
};

// One axis of a pose; the values are the C API's HEADSHOT_AXIS_.
UENUM(BlueprintType)
enum class EHeadshotAxis : uint8
{
	Yaw = 0,
	Pitch = 1,
	Roll = 2,
	X = 3,
	Y = 4,
	Z = 5,
};

// The lock-on screen's words, for a game to put in its own voice. Each left empty is the plugin's own, in the player's
// language (UHeadshotSubsystem::LockOnLanguage).
USTRUCT(BlueprintType)
struct HEADSHOT_API FHeadshotLockOnText
{
	GENERATED_BODY()

	// While no head is seen. Empty: "Looking for your face".
	UPROPERTY(EditAnywhere, BlueprintReadWrite, Category = "Headshot")
	FText Looking;
	// Under Looking. Empty: "Make sure the camera can see you."
	UPROPERTY(EditAnywhere, BlueprintReadWrite, Category = "Headshot")
	FText LookingMore;
	// While a head is seen and the tracker waits for it to keep still. Empty: "Hold still and look at the dot".
	UPROPERTY(EditAnywhere, BlueprintReadWrite, Category = "Headshot")
	FText Still;
	// Once locked on, for a moment before the screen goes. Empty: "Tracking".
	UPROPERTY(EditAnywhere, BlueprintReadWrite, Category = "Headshot")
	FText Locked;
};

// A camera the tracker can open: Id for UHeadshotSubsystem's CameraId, Label to show the player.
USTRUCT(BlueprintType)
struct HEADSHOT_API FHeadshotCamera
{
	GENERATED_BODY()

	UPROPERTY(BlueprintReadOnly, Category = "Headshot")
	FString Id;
	UPROPERTY(BlueprintReadOnly, Category = "Headshot")
	FString Label;
};

// A head pose relative to the centre (an OpenTrack sender's own centre while one is followed), on OpenTrack's axes: X, Y and Z are sway, heave and surge in
// centimetres; Yaw, Pitch and Roll are degrees. One to one with the head unless a response is set.
USTRUCT(BlueprintType)
struct HEADSHOT_API FHeadshotPose
{
	GENERATED_BODY()

	UPROPERTY(BlueprintReadOnly, Category = "Headshot")
	double X = 0;
	UPROPERTY(BlueprintReadOnly, Category = "Headshot")
	double Y = 0;
	UPROPERTY(BlueprintReadOnly, Category = "Headshot")
	double Z = 0;
	UPROPERTY(BlueprintReadOnly, Category = "Headshot")
	double Yaw = 0;
	UPROPERTY(BlueprintReadOnly, Category = "Headshot")
	double Pitch = 0;
	UPROPERTY(BlueprintReadOnly, Category = "Headshot")
	double Roll = 0;
	// The first pose from a new centre.
	UPROPERTY(BlueprintReadOnly, Category = "Headshot")
	bool bRecentered = false;
	// When its frame was captured, on the library's clock.
	UPROPERTY(BlueprintReadOnly, Category = "Headshot")
	int64 CaptureNs = 0;

	// The pose as an offset of the view on Unreal's axes (X forward, Y right, Z up, centimetres): OpenTrack's
	// roll and its sway and surge come the other way.
	FTransform ToView() const
	{
		return FTransform(FRotator(Pitch, Yaw, -Roll), FVector(-Z, -X, Y));
	}
};
