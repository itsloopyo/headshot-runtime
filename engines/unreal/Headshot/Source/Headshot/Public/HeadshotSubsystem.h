// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

#pragma once

#include "CoreMinimal.h"
#include "Engine/EngineTypes.h"
#include "HeadshotSession.h"
#include "HeadshotTypes.h"
#include "Subsystems/GameInstanceSubsystem.h"
#include "Tickable.h"
#include "HeadshotSubsystem.generated.h"

class APlayerCameraManager;
class APlayerController;
class SHeadshotLockOn;
class UGameViewportClient;
class UHeadshotCameraModifier;

DECLARE_LOG_CATEGORY_EXTERN(LogHeadshot, Log, All);

DECLARE_DYNAMIC_MULTICAST_DELEGATE_TwoParams(FHeadshotStatusChanged, EHeadshotStatus, Status, const FString&, Message);
DECLARE_DYNAMIC_MULTICAST_DELEGATE_OneParam(FHeadshotCentreTaken, const FString&, Kept);
DECLARE_DYNAMIC_MULTICAST_DELEGATE(FHeadshotCentreMissed);
DECLARE_DYNAMIC_MULTICAST_DELEGATE_OneParam(FHeadshotRecenterExternal, const FString&, Message);
DECLARE_DYNAMIC_MULTICAST_DELEGATE_TwoParams(FHeadshotCamerasListed, const TArray<FHeadshotCamera>&, Cameras, const FString&, Why);
DECLARE_DYNAMIC_MULTICAST_DELEGATE_TwoParams(FHeadshotSourceChanged, EHeadshotSource, Source, const FString&, Message);

// Head tracking from the player's webcam, one per game. The nets load when the game starts; the camera
// opens on TurnOn. While tracking, a camera modifier on the first local player's camera manager turns and
// moves the view by the head, after everything else that places the camera, so spring arms and camera
// managers do not undo it and it never adds up. The first time, the tracker locks on: the player looks at the screen
// and keeps still for a second and a half, and the view stays where it stood until then, with a screen that says so
// (bLockOnScreen). Every failure is a status or a log line, never a stop.
// While tracking is on it also listens for OpenTrack on UDP (SetOpenTrackPort): from a sender's first packet it
// follows the sender and lets the webcam go, and one second after the last packet it opens the webcam again.
UCLASS(Config = Game)
class HEADSHOT_API UHeadshotSubsystem : public UGameInstanceSubsystem, public FTickableGameObject
{
	GENERATED_BODY()

public:
	// Not on a dedicated server, which has no player to track (and in play-in-editor as a client would take the one
	// session a process may have).
	virtual bool ShouldCreateSubsystem(UObject* Outer) const override;
	virtual void Initialize(FSubsystemCollectionBase& Collection) override;
	virtual void Deinitialize() override;

	// Opens the camera and follows the head.
	UFUNCTION(BlueprintCallable, Category = "Headshot")
	void TurnOn();

	// Closes the camera; the nets stay loaded.
	UFUNCTION(BlueprintCallable, Category = "Headshot")
	void TurnOff();

	UFUNCTION(BlueprintPure, Category = "Headshot")
	bool IsTrackingOn() const { return bTrackingOn; }

	// Asks for the cameras; OnCamerasListed gives them, for a setting the player picks CameraId from.
	UFUNCTION(BlueprintCallable, Category = "Headshot")
	void ListCameras();

	// Makes where the head is now the centre. Bind it to an action in the game's input. While an OpenTrack sender is
	// followed it does nothing and broadcasts OnRecenterExternal.
	UFUNCTION(BlueprintCallable, Category = "Headshot")
	void Recenter();

	// A centre from OnCentreTaken in an earlier session, for a game that keeps its own. One taken at another
	// field of view or by an older version is refused, which is normal: the next centre taken replaces it.
	UFUNCTION(BlueprintCallable, Category = "Headshot")
	void SetCentre(const FString& Kept);

	// The smoothing: "off", "accela", "one-euro", "steady" or "headlock", amount from 0 to 1.
	UFUNCTION(BlueprintCallable, Category = "Headshot")
	void SetSmoothing(const FString& Filter, float Amount);

	// The camera's diagonal field of view in degrees, or 0 (until set) to find it: the one the camera's maker lists, for a
	// camera the tracker knows, or else one measured with the camera's tilt a few seconds after it opens. A new centre is
	// taken unless the camera is already read at that field of view.
	UFUNCTION(BlueprintCallable, Category = "Headshot")
	void SetFovDeg(float FovDeg);

	UFUNCTION(BlueprintPure, Category = "Headshot")
	float GetFovDeg() const { return FovDeg; }

	// The UDP port OpenTrack poses are listened for on while tracking is on, 1 to 65535, or 0 for none; 4242 until
	// set. A port the library refuses is logged and not taken.
	UFUNCTION(BlueprintCallable, Category = "Headshot")
	void SetOpenTrackPort(int32 Port);

	UFUNCTION(BlueprintPure, Category = "Headshot")
	int32 GetOpenTrackPort() const { return OpenTrackPort; }

	// Listen for OpenTrack on this machine alone (127.0.0.1), so a sender on another machine is not heard. False by
	// default: a phone on the network can send.
	UFUNCTION(BlueprintCallable, Category = "Headshot")
	void SetOpenTrackLocalOnly(bool bLocalOnly);

	UFUNCTION(BlueprintPure, Category = "Headshot")
	bool GetOpenTrackLocalOnly() const { return bOpenTrackLocalOnly; }

	// How far one axis goes in the game for how far the head went. Sensitivity, 0.1 to 5, scales what the curve gives.
	// The curve goes through up to 5 points each way, X how far the head is from the centre and Y what that becomes at a
	// sensitivity of 1, in degrees or centimetres. bLinked uses Pos both ways; a side with no points is one to one. For
	// the webcam's poses, and an OpenTrack sender's too with SetOpenTrackResponse.
	UFUNCTION(BlueprintCallable, Category = "Headshot", meta = (AutoCreateRefTerm = "Pos,Neg"))
	void SetResponse(EHeadshotAxis Axis, float Sensitivity, bool bLinked, const TArray<FVector2D>& Pos, const TArray<FVector2D>& Neg);

	// The curves of all six axes at once: "even" (one to one), "cockpit" or "look-behind". The sensitivities stay.
	UFUNCTION(BlueprintCallable, Category = "Headshot")
	void SetResponsePreset(const FString& Preset);

	// Shape an OpenTrack sender's poses by the response too. False by default: OpenTrack has curves of its own, and
	// with both the one is on top of the other.
	UFUNCTION(BlueprintCallable, Category = "Headshot")
	void SetOpenTrackResponse(bool bOn);

	UFUNCTION(BlueprintPure, Category = "Headshot")
	bool GetOpenTrackResponse() const { return bOpenTrackResponse; }

	// Where the poses come from now.
	UFUNCTION(BlueprintPure, Category = "Headshot")
	EHeadshotSource GetSource() const { return Source; }

	// The camera to open by its id (from ListCameras); empty (the default) for, on Windows, the first that gives a
	// picture, a real camera, or a virtual one (NDI's, say) only when there is no real camera, and elsewhere the system's default. Taken at the next TurnOn.
	UPROPERTY(BlueprintReadWrite, Category = "Headshot")
	FString CameraId;

	// Measure the camera's tilt from its first frames and again at each recenter and level the centre by it, so that a lean toward the screen moves
	// the view forward however the head was pitched (a turn of the head is read in its own frame and turns the view
	// about the vertical either way). Read from the game's config when the game starts
	// (bCameraTilt=False under [/Script/Headshot.HeadshotSubsystem] in DefaultGame.ini turns it off).
	UPROPERTY(Config, BlueprintReadOnly, Category = "Headshot")
	bool bCameraTilt = true;

	// Keep each camera's centre in GameUserSettings.ini, per camera and field of view, and give it back when that
	// camera opens.
	UPROPERTY(BlueprintReadWrite, Category = "Headshot")
	bool bKeepCentre = true;

	// Turn and move the first local player's view by the head. Off: the pose is only read (GetPose), for a game
	// that applies it itself.
	UPROPERTY(BlueprintReadWrite, Category = "Headshot")
	bool bApplyToView = true;

	// Show the plugin's lock-on screen over the game while the tracker locks on. Off: draw your own from IsLockingOn,
	// GetLockOn and GetStatus. Read from the game's config when the game starts (bLockOnScreen=False under
	// [/Script/Headshot.HeadshotSubsystem] in DefaultGame.ini turns it off), and may be set later.
	UPROPERTY(Config, BlueprintReadWrite, Category = "Headshot")
	bool bLockOnScreen = true;

	// Shown on the lock-on screen to a player who has not locked on after 6 seconds: the place to name the button that
	// calls Recenter ("Or press R to lock on now.").
	UPROPERTY(BlueprintReadWrite, Category = "Headshot")
	FText LockOnHint;

	// The lock-on screen's other words. Those left empty are the plugin's own, in the player's language.
	UPROPERTY(BlueprintReadWrite, Category = "Headshot")
	FHeadshotLockOnText LockOnText;

	// The language of the lock-on screen's own words, as a tag such as "de" or "pt-BR". Empty: the current culture's in
	// a game localized into more than one culture, otherwise the system's. The plugin has words for en, de, es, fr, it,
	// ja, ko, nl, pl, pt (Brazilian), ru, tr, uk, zh-Hans and zh-Hant, and uses English for any other. Read when the
	// lock-on screen comes up.
	UPROPERTY(Config, BlueprintReadWrite, Category = "Headshot")
	FString LockOnLanguage;

	// The lock-on screen's colours: the mark (and the brackets once locked on), the words and brackets, and what covers
	// the game until it locks on, which should stay translucent for the game to show through. Read from the game's
	// config when the game starts (LockOnAccent=(R=1,G=0,B=0,A=1) under [/Script/Headshot.HeadshotSubsystem] in
	// DefaultGame.ini), and may be set later.
	UPROPERTY(Config, BlueprintReadWrite, Category = "Headshot")
	FLinearColor LockOnAccent = FLinearColor(0.87f, 0.38f, 0.04f);
	UPROPERTY(Config, BlueprintReadWrite, Category = "Headshot")
	FLinearColor LockOnInk = FLinearColor(0.88f, 0.87f, 0.82f);
	UPROPERTY(Config, BlueprintReadWrite, Category = "Headshot")
	FLinearColor LockOnBackdrop = FLinearColor(0, 0, 0, 0.5f);

	// How near the tracker is to its first centre: 0 with no head or one moving, up towards 1 while the head keeps
	// still, and exactly 1 once there is a centre, taken or kept. 1 too while an OpenTrack sender is followed.
	UFUNCTION(BlueprintPure, Category = "Headshot")
	float GetLockOn() const { return LockOn; }

	// The webcam is being read and there is no centre yet: the view stays where it stood until the player looks at the
	// screen and keeps still. A good time for a game to pause. False again once no head has been seen for 10 seconds, so
	// a covered camera does not keep the game waiting, until one is.
	UFUNCTION(BlueprintPure, Category = "Headshot")
	bool IsLockingOn() const { return bLockingOn; }

	UFUNCTION(BlueprintPure, Category = "Headshot")
	EHeadshotStatus GetStatus() const { return Status; }

	UFUNCTION(BlueprintPure, Category = "Headshot")
	FString GetStatusMessage() const { return StatusMessage; }

	// This frame's pose; false while no head is followed, and until the tracker has locked on.
	UFUNCTION(BlueprintPure, Category = "Headshot")
	bool GetPose(FHeadshotPose& Pose) const;

	// The offset the view is moved by this frame, in the view's own space: the pose on Unreal's axes, eased back to
	// none while no head is followed.
	UFUNCTION(BlueprintPure, Category = "Headshot")
	FTransform GetViewOffset() const { return ViewOffset; }

	// Where the player's aim falls on the viewport this frame, in pixels, for a crosshair widget to put itself on each
	// tick (a UMG position is that divided by the viewport's scale). The head turns the view and not the aim, so a
	// crosshair fixed to the middle of the screen marks where the head looks. The aim is the view as the camera
	// manager placed it, before the head moved it; the point marked is the first thing a line along it hits on
	// ReticleChannel within ReticleRange (else the end of that line), never the player's own pawn, seen through the
	// view the player sees. While the head does not move the view that is the middle of it, and no line is traced.
	// False while that point is behind the view, or with no local player.
	UFUNCTION(BlueprintCallable, Category = "Headshot")
	bool GetAimScreenPosition(FVector2D& ScreenPosition) const;

	// How far the aim is followed for something it hits, in centimetres: 100000 (1 km) until set.
	UPROPERTY(BlueprintReadWrite, Category = "Headshot")
	float ReticleRange = 100000;

	// The trace channel the aim's line hits on: Visibility until set.
	UPROPERTY(BlueprintReadWrite, Category = "Headshot")
	TEnumAsByte<ECollisionChannel> ReticleChannel = ECC_Visibility;

	friend class FHeadshotAimTest;

	// A pose as an offset of the view on Unreal's axes.
	UFUNCTION(BlueprintPure, Category = "Headshot")
	static FTransform PoseToView(const FHeadshotPose& Pose) { return Pose.ToView(); }

	UPROPERTY(BlueprintAssignable, Category = "Headshot")
	FHeadshotStatusChanged OnStatusChanged;

	// A centre was taken (by Recenter, or by the tracker once the head settles), or levelled by the camera's measured
	// tilt.
	UPROPERTY(BlueprintAssignable, Category = "Headshot")
	FHeadshotCentreTaken OnCentreTaken;

	// A recenter found no head within a quarter of a second.
	UPROPERTY(BlueprintAssignable, Category = "Headshot")
	FHeadshotCentreMissed OnCentreMissed;

	// A Recenter was asked while an OpenTrack sender is followed, and nothing was done: the sender is recentred in the
	// sender. The message is words to show the player.
	UPROPERTY(BlueprintAssignable, Category = "Headshot")
	FHeadshotRecenterExternal OnRecenterExternal;

	// The cameras ListCameras asked for, or none with why.
	UPROPERTY(BlueprintAssignable, Category = "Headshot")
	FHeadshotCamerasListed OnCamerasListed;

	// The poses come from elsewhere now, and why. Broadcast too when TurnOff takes it back to the webcam.
	UPROPERTY(BlueprintAssignable, Category = "Headshot")
	FHeadshotSourceChanged OnSourceChanged;

	// The session, for what this subsystem does not cover; not open while unavailable or failed.
	FHeadshotSession& Session() { return Tracker; }

	// Reads the pose for now and eases the view offset (once a frame, from whichever asks first: the camera modifier
	// as the camera is placed, or the subsystem's tick).
	void SampleView(float DeltaTime);

	virtual void Tick(float DeltaTime) override;
	virtual TStatId GetStatId() const override;
	virtual ETickableTickType GetTickableTickType() const override;
	virtual bool IsTickableWhenPaused() const override { return true; }
	// (Ticks on after the session was closed through Session(), to let it go once.)
	virtual bool IsTickable() const override { return Tracker.IsOpen() || bOpened; }

private:
	void Ask(int32 Code, bool bCamera);
	void TakeEvents();
	void Close();
	void Unavailable(const FString& Why);
	void SetStatus(EHeadshotStatus NewStatus, const FString& Message);
	void SetSource(EHeadshotSource NewSource, const FString& Message);
	void PutModifier();
	void ShowLock(float DeltaTime, bool bStarted, bool bTracking);
	void TakeDownLock();
	bool Aim(APlayerController*& Player, FVector& Location, FRotator& Rotation) const;
	void TraceAim();
	FString CentreKey() const;

	FHeadshotSession Tracker;
	bool bOpened = false;
	EHeadshotStatus Status = EHeadshotStatus::Off;
	FString StatusMessage;
	bool bTrackingOn = false;
	float FovDeg = 0;
	// The library's own, which a new session listens on.
	int32 OpenTrackPort = 4242;
	bool bOpenTrackLocalOnly = false;
	bool bOpenTrackResponse = false;
	EHeadshotSource Source = EHeadshotSource::Webcam;
	FString OpenCamera;
	float LockOn = 0;
	bool bLockingOn = false;
	// The frames read when the camera opened: no lock is waited for before its first.
	uint64 FramesAtStart = 0;
	TSharedPtr<SHeadshotLockOn> LockScreen;
	FString LockScreenLanguage;
	TWeakObjectPtr<UGameViewportClient> LockViewport;
	double LockSteppedAt = 0;
	float NoHeadFor = 0;
	bool bHasPose = false;
	FHeadshotPose Pose;
	FTransform ViewOffset = FTransform::Identity;
	uint64 SampledFrame = MAX_uint64;
	TWeakObjectPtr<UHeadshotCameraModifier> Modifier;
	TWeakObjectPtr<APlayerCameraManager> ModifiedCamera;
	// How far along the aim GetAimScreenPosition marks: to what the line hit at the last tick, once there was one.
	double AimDistance = 0;
	bool bAimTraced = false;
	// (The aim is traced only for a game that asks where it falls.)
	mutable bool bAimAsked = false;
};
