// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

#include "HeadshotSubsystem.h"

#include "Camera/PlayerCameraManager.h"
#include "Engine/Engine.h"
#include "Engine/GameInstance.h"
#include "Engine/GameViewportClient.h"
#include "GameFramework/Pawn.h"
#include "GameFramework/PlayerController.h"
#include "HeadshotAim.h"
#include "HeadshotCameraModifier.h"
#include "IXRTrackingSystem.h"
#include "Internationalization/Culture.h"
#include "Internationalization/Internationalization.h"
#include "Internationalization/TextLocalizationManager.h"
#include "Misc/ConfigCacheIni.h"
#include "Misc/SecureHash.h"
#include "SHeadshotLockOn.h"

DEFINE_LOG_CATEGORY(LogHeadshot);

namespace
{
// How quickly the view goes back to where it stood once no head is followed, per second.
constexpr float SettlePerSecond = 3.f;
const TCHAR* const CentresSection = TEXT("Headshot.Centres");

bool XrActive()
{
	return GEngine && GEngine->XRSystem.IsValid() && GEngine->XRSystem->IsHeadTrackingAllowed();
}
}

bool UHeadshotSubsystem::ShouldCreateSubsystem(UObject* Outer) const
{
	const UGameInstance* Game = Cast<UGameInstance>(Outer);
	return Super::ShouldCreateSubsystem(Outer) && !(Game && Game->IsDedicatedServerInstance());
}

void UHeadshotSubsystem::Initialize(FSubsystemCollectionBase& Collection)
{
	Super::Initialize(Collection);
	if (XrActive())
	{
		Unavailable(TEXT("an XR headset drives the view"));
		return;
	}
	FString Why;
	if (!FHeadshotSession::Available(Why))
	{
		Unavailable(Why);
		return;
	}
	if (Tracker.Open(FovDeg, HEADSHOT_BACKEND_DEFAULT, false, HEADSHOT_POSE_READS_DEFAULT, bCameraTilt ? HEADSHOT_CAMERA_TILT_ON : HEADSHOT_CAMERA_TILT_OFF) < 0)
	{
		Unavailable(Tracker.LastError());
		return;
	}
	bOpened = true;
	SetStatus(EHeadshotStatus::Loading, FString());
}

void UHeadshotSubsystem::Deinitialize()
{
	Close();
	Super::Deinitialize();
}

void UHeadshotSubsystem::TurnOn()
{
	bTrackingOn = true;
	if (!Tracker.IsOpen()) return;
	if (Status == EHeadshotStatus::CameraLost) SetStatus(EHeadshotStatus::Starting, FString());
	Ask(Tracker.Start(CameraId), true);
}

void UHeadshotSubsystem::TurnOff()
{
	bTrackingOn = false;
	if (!Tracker.IsOpen()) return;
	if (Status == EHeadshotStatus::CameraLost) SetStatus(EHeadshotStatus::Off, FString());
	Ask(Tracker.Stop(), true);
	// (The library gives no source event for a stop: it lets an OpenTrack sender go with tracking.)
	SetSource(EHeadshotSource::Webcam, TEXT("tracking was turned off"));
}

void UHeadshotSubsystem::ListCameras()
{
	if (Tracker.IsOpen())
		Ask(Tracker.ListCameras(), false);
	else
		OnCamerasListed.Broadcast(TArray<FHeadshotCamera>(), StatusMessage.IsEmpty() ? FString(TEXT("the tracker is not loaded")) : StatusMessage);
}

void UHeadshotSubsystem::Recenter()
{
	if (Tracker.IsOpen()) Ask(Tracker.Recenter(), false);
}

void UHeadshotSubsystem::SetCentre(const FString& Kept)
{
	if (Tracker.IsOpen()) Ask(Tracker.SetCentre(Kept), false);
}

void UHeadshotSubsystem::SetSmoothing(const FString& Filter, float Amount)
{
	if (Tracker.IsOpen()) Ask(Tracker.SetSmoothing(Filter, Amount), false);
}

void UHeadshotSubsystem::SetResponse(EHeadshotAxis Axis, float Sensitivity, bool bLinked, const TArray<FVector2D>& Pos, const TArray<FVector2D>& Neg)
{
	if (Tracker.IsOpen()) Ask(Tracker.SetResponse(int32(Axis), Sensitivity, bLinked, Pos, Neg), false);
}

void UHeadshotSubsystem::SetResponsePreset(const FString& Preset)
{
	if (Tracker.IsOpen()) Ask(Tracker.SetResponsePreset(Preset), false);
}

void UHeadshotSubsystem::SetOpenTrackResponse(bool bOn)
{
	if (Tracker.IsOpen() && Tracker.SetOpenTrackResponse(bOn) < 0)
	{
		UE_LOG(LogHeadshot, Warning, TEXT("Headshot: %s"), *Tracker.LastError());
		return;
	}
	bOpenTrackResponse = bOn;
}

void UHeadshotSubsystem::SetFovDeg(float NewFovDeg)
{
	if (Tracker.IsOpen() && Tracker.SetFov(NewFovDeg) < 0)
	{
		UE_LOG(LogHeadshot, Warning, TEXT("Headshot: %s"), *Tracker.LastError());
		return;
	}
	FovDeg = NewFovDeg;
}

void UHeadshotSubsystem::SetOpenTrackPort(int32 Port)
{
	if (Tracker.IsOpen() && Tracker.SetOpenTrackPort(Port) < 0)
	{
		UE_LOG(LogHeadshot, Warning, TEXT("Headshot: %s"), *Tracker.LastError());
		return;
	}
	OpenTrackPort = Port;
}

void UHeadshotSubsystem::SetOpenTrackLocalOnly(bool bLocalOnly)
{
	if (Tracker.IsOpen() && Tracker.SetOpenTrackLocalOnly(bLocalOnly) < 0)
	{
		UE_LOG(LogHeadshot, Warning, TEXT("Headshot: %s"), *Tracker.LastError());
		return;
	}
	bOpenTrackLocalOnly = bLocalOnly;
}

bool UHeadshotSubsystem::GetPose(FHeadshotPose& OutPose) const
{
	OutPose = Pose;
	return bHasPose;
}

// A call's code: one the state does not take (a stop with the camera closed) is nothing; a start or stop that fails
// loses the camera; anything else says why in the log.
void UHeadshotSubsystem::Ask(int32 Code, bool bCamera)
{
	if (Code >= 0 || Code == HEADSHOT_ERR_STATE) return;
	UE_LOG(LogHeadshot, Warning, TEXT("Headshot: %s"), *Tracker.LastError());
	if (bCamera) SetStatus(EHeadshotStatus::CameraLost, Tracker.LastError());
}

void UHeadshotSubsystem::Tick(float DeltaTime)
{
	// (A game may start its XR system after the game instance did.)
	if (XrActive())
	{
		Close();
		Unavailable(TEXT("an XR headset drives the view"));
		return;
	}
	if (!Tracker.IsOpen())
	{
		Close();
		Unavailable(TEXT("the session was closed outside the subsystem"));
		return;
	}
	TakeEvents();
	if (!Tracker.IsOpen()) return;
	FHeadshotPoll Poll;
	if (Tracker.Poll(Poll) < 0)
	{
		UE_LOG(LogHeadshot, Warning, TEXT("Headshot: %s"), *Tracker.LastError());
		return;
	}
	const bool bStarted = Poll.State == HEADSHOT_STATE_STARTED;
	LockOn = Poll.LockOn;
	bLockingOn = bStarted && Source == EHeadshotSource::Webcam && LockOn < 1.f && Poll.FramesRead > FramesAtStart;
	// (On real time, as the game may be paused or slowed.)
	const double Now = FPlatformTime::Seconds();
	const float RealTime = float(FMath::Min(Now - LockSteppedAt, 0.1));
	LockSteppedAt = Now;
	// A lock is not waited for once no head has been seen for 10 seconds, until one is: the camera may be covered.
	NoHeadFor = bLockingOn && !Poll.bTracking ? NoHeadFor + RealTime : 0.f;
	bLockingOn &= NoHeadFor < 10.f;
	ShowLock(RealTime, bStarted, Poll.bTracking);
	const bool bLost = Status == EHeadshotStatus::CameraLost;
	switch (Poll.State)
	{
	case HEADSHOT_STATE_LOADING:
		if (!bLost) SetStatus(EHeadshotStatus::Loading, FString());
		break;
	case HEADSHOT_STATE_READY:
		if (!bLost) SetStatus(EHeadshotStatus::Off, FString());
		break;
	case HEADSHOT_STATE_STARTING:
		SetStatus(EHeadshotStatus::Starting, FString());
		break;
	case HEADSHOT_STATE_STARTED:
	{
		// (Made once, not as a new FString each tick.)
		static const FString OpenTrack(TEXT("OpenTrack")), OpenTrackRemote(TEXT("OpenTrack from another machine")), Camera;
		const FString& Origin = Source == EHeadshotSource::OpenTrack ? OpenTrack : Source == EHeadshotSource::OpenTrackRemote ? OpenTrackRemote : Camera;
		SetStatus(Poll.bTracking ? EHeadshotStatus::Tracking : EHeadshotStatus::NoFace, Origin);
		break;
	}
	default:
		break;
	}
	if (bApplyToView) PutModifier();
	SampleView(DeltaTime);
	TraceAim();
}

void UHeadshotSubsystem::SampleView(float DeltaTime)
{
	if (SampledFrame == GFrameCounter || !Tracker.IsOpen()) return;
	SampledFrame = GFrameCounter;
	// (Before there is a centre a pose is the camera's view of the head, which would throw the view aside.)
	const int32 Got = LockOn < 1.f ? 0 : Tracker.PoseAt(FHeadshotSession::NowNs(), Pose);
	if (Got < 0) UE_LOG(LogHeadshot, Warning, TEXT("Headshot: %s"), *Tracker.LastError());
	bHasPose = Got == 1;
	if (bHasPose)
	{
		ViewOffset = Pose.ToView();
		return;
	}
	const float K = 1.f - FMath::Exp(-SettlePerSecond * DeltaTime);
	ViewOffset.SetLocation(FMath::Lerp(ViewOffset.GetLocation(), FVector::ZeroVector, K));
	ViewOffset.SetRotation(FQuat::Slerp(ViewOffset.GetRotation(), FQuat::Identity, K));
}

// (Put on the viewport again if the game has cleared it.)
void UHeadshotSubsystem::ShowLock(float DeltaTime, bool bStarted, bool bTracking)
{
	UGameViewportClient* Viewport = GetGameInstance() ? GetGameInstance()->GetGameViewportClient() : nullptr;
	if (!bLockOnScreen || !bStarted || !Viewport || (!LockScreen && !bLockingOn))
	{
		TakeDownLock();
		return;
	}
	if (!LockScreen)
	{
		LockScreen = SNew(SHeadshotLockOn);
		// (A game with no localization of its own stays in its native culture whatever the player's system is in.)
		LockScreenLanguage = !LockOnLanguage.IsEmpty() ? LockOnLanguage
			: FTextLocalizationManager::Get().GetLocalizedCultureNames(ELocalizationLoadFlags::Game).Num() > 1 ? FInternationalization::Get().GetCurrentLanguage()->GetName()
			: FPlatformMisc::GetDefaultLanguage();
	}
	if (LockViewport.Get() != Viewport || !LockScreen->IsParentValid())
	{
		if (UGameViewportClient* Last = LockViewport.Get()) Last->RemoveViewportWidgetContent(LockScreen.ToSharedRef());
		Viewport->AddViewportWidgetContent(LockScreen.ToSharedRef(), 10000);
		LockViewport = Viewport;
	}
	LockScreen->Accent = LockOnAccent;
	LockScreen->Ink = LockOnInk;
	LockScreen->Backdrop = LockOnBackdrop;
	LockScreen->Step(DeltaTime, bLockingOn, LockOn, bTracking, LockOnText, LockOnHint, LockScreenLanguage);
	if (!bLockingOn && !LockScreen->bShown) TakeDownLock();
}

void UHeadshotSubsystem::TakeDownLock()
{
	if (!LockScreen) return;
	if (UGameViewportClient* Viewport = LockViewport.Get()) Viewport->RemoveViewportWidgetContent(LockScreen.ToSharedRef());
	LockScreen.Reset();
	LockViewport.Reset();
}

// (Put again whenever the player's camera manager is another than the one it was put on: a new player controller
// brings a new one, and the old modifier is only collected later.)
void UHeadshotSubsystem::PutModifier()
{
	const UGameInstance* Game = GetGameInstance();
	APlayerController* Player = Game ? Game->GetFirstLocalPlayerController() : nullptr;
	if (!Player || !Player->PlayerCameraManager) return;
	if (Modifier.IsValid() && ModifiedCamera.Get() == Player->PlayerCameraManager) return;
	ModifiedCamera = Player->PlayerCameraManager;
	Modifier = Cast<UHeadshotCameraModifier>(Player->PlayerCameraManager->AddNewCameraModifier(UHeadshotCameraModifier::StaticClass()));
}

// The view the modifier was handed, or with no modifier moving the view, the camera manager's own.
bool UHeadshotSubsystem::Aim(APlayerController*& Player, FVector& Location, FRotator& Rotation) const
{
	const UGameInstance* Game = GetGameInstance();
	Player = Game ? Game->GetFirstLocalPlayerController() : nullptr;
	if (!Player || !Player->PlayerCameraManager) return false;
	if (Modifier.IsValid() && ModifiedCamera.Get() == Player->PlayerCameraManager && Modifier->GetAim(Location, Rotation)) return true;
	Location = Player->PlayerCameraManager->GetCameraLocation();
	Rotation = Player->PlayerCameraManager->GetCameraRotation();
	return true;
}

void UHeadshotSubsystem::TraceAim()
{
	APlayerController* Player;
	FVector From;
	FRotator Rotation;
	const bool bMoved = !ViewOffset.GetLocation().IsNearlyZero(1e-3) || !ViewOffset.GetRotation().Equals(FQuat::Identity, 1e-6);
	if (!bAimAsked || !bMoved || !Aim(Player, From, Rotation)) return;
	AimDistance = HeadshotAim::Distance(*Player->GetWorld(), From, Rotation.Vector(), ReticleRange, ReticleChannel, Player->GetPawn());
	bAimTraced = true;
}

bool UHeadshotSubsystem::GetAimScreenPosition(FVector2D& ScreenPosition) const
{
	bAimAsked = true;
	ScreenPosition = FVector2D::ZeroVector;
	APlayerController* Player;
	FVector From;
	FRotator Rotation;
	if (!Aim(Player, From, Rotation)) return false;
	return Player->ProjectWorldLocationToScreen(From + Rotation.Vector() * (bAimTraced ? AimDistance : ReticleRange), ScreenPosition);
}

void UHeadshotSubsystem::TakeEvents()
{
	FHeadshotEvent Event;
	// (A handler of a delegate below may close the session.)
	while (Tracker.IsOpen())
	{
		const int32 Got = Tracker.NextEvent(Event);
		if (Got < 0)
		{
			UE_LOG(LogHeadshot, Warning, TEXT("Headshot: %s"), *Tracker.LastError());
			return;
		}
		if (Got == 0) return;
		switch (Event.Type)
		{
		case HEADSHOT_EVENT_STARTED:
		{
			// (Empty when the camera is closed again already, by a stop asked as it opened.)
			FHeadshotCamera Open;
			OpenCamera = Tracker.Camera(Open) >= 0 ? Open.Id : FString();
			FHeadshotPoll Opened;
			if (Tracker.Poll(Opened) >= 0) FramesAtStart = Opened.FramesRead;
			FString Kept;
			if (bKeepCentre && !OpenCamera.IsEmpty() && GConfig->GetString(CentresSection, *CentreKey(), Kept, GGameUserSettingsIni))
				Ask(Tracker.SetCentre(Kept), false);
			break;
		}
		case HEADSHOT_EVENT_START_FAILED:
		case HEADSHOT_EVENT_ENDED:
			// (With tracking turned off since, this is the camera closing as asked: a stop that caught a start
			// before it opened gives "closed before it was opened".)
			if (!bTrackingOn) break;
			UE_LOG(LogHeadshot, Warning, TEXT("Headshot: %s"), *Event.Message);
			SetStatus(EHeadshotStatus::CameraLost, Event.Message);
			break;
		case HEADSHOT_EVENT_CENTRE_TAKEN:
		case HEADSHOT_EVENT_CENTRE_LEVELLED:
		{
			FString Kept;
			if (Tracker.Kept(Kept) < 0)
			{
				UE_LOG(LogHeadshot, Warning, TEXT("Headshot: the new centre could not be read: %s"), *Tracker.LastError());
				break;
			}
			if (bKeepCentre && !OpenCamera.IsEmpty())
			{
				GConfig->SetString(CentresSection, *CentreKey(), *Kept, GGameUserSettingsIni);
				GConfig->Flush(false, GGameUserSettingsIni);
			}
			OnCentreTaken.Broadcast(Kept);
			break;
		}
		case HEADSHOT_EVENT_CENTRE_MISSED:
			OnCentreMissed.Broadcast();
			break;
		case HEADSHOT_EVENT_RECENTER_EXTERNAL:
			OnRecenterExternal.Broadcast(Event.Message);
			break;
		case HEADSHOT_EVENT_CAMERAS:
		{
			TArray<FHeadshotCamera> Cameras;
			FString Why = Event.Message;
			if (Why.IsEmpty() && Tracker.Cameras(Cameras) < 0) Why = Tracker.LastError();
			if (!Why.IsEmpty()) UE_LOG(LogHeadshot, Warning, TEXT("Headshot: the cameras could not be listed: %s"), *Why);
			OnCamerasListed.Broadcast(Cameras, Why);
			break;
		}
		case HEADSHOT_EVENT_SOURCE:
			// (One queued before a TurnOff: tracking is off now, and the source back to the webcam.)
			if (!bTrackingOn) break;
			UE_LOG(LogHeadshot, Log, TEXT("Headshot: %s"), *Event.Message);
			{
				// (The webcam opens again some time after it is the source again.)
				FHeadshotPoll Switched;
				if (Tracker.Poll(Switched) >= 0) FramesAtStart = Switched.FramesRead;
			}
			SetSource(static_cast<EHeadshotSource>(Event.Count), Event.Message);
			break;
		case HEADSHOT_EVENT_ERROR:
			UE_LOG(LogHeadshot, Warning, TEXT("Headshot: %s"), *Event.Message);
			break;
		case HEADSHOT_EVENT_EVENTS_DROPPED:
			UE_LOG(LogHeadshot, Warning, TEXT("Headshot: %llu events were dropped before they were read"), Event.Count);
			break;
		case HEADSHOT_EVENT_FAILED:
			UE_LOG(LogHeadshot, Error, TEXT("Headshot head tracking stopped: %s"), *Event.Message);
			Close();
			SetStatus(EHeadshotStatus::Failed, Event.Message);
			return;
		default:
			break;
		}
	}
}

void UHeadshotSubsystem::Close()
{
	Tracker.Close();
	bOpened = false;
	Source = EHeadshotSource::Webcam;
	bHasPose = false;
	LockOn = 0;
	bLockingOn = false;
	FramesAtStart = 0;
	NoHeadFor = 0;
	TakeDownLock();
	ViewOffset = FTransform::Identity;
	if (UHeadshotCameraModifier* Put = Modifier.Get())
	{
		if (APlayerCameraManager* Camera = ModifiedCamera.Get()) Camera->RemoveCameraModifier(Put);
	}
	Modifier.Reset();
	ModifiedCamera.Reset();
}

void UHeadshotSubsystem::Unavailable(const FString& Why)
{
	UE_LOG(LogHeadshot, Warning, TEXT("Headshot head tracking is off: %s"), *Why);
	SetStatus(EHeadshotStatus::Unavailable, Why);
}

void UHeadshotSubsystem::SetStatus(EHeadshotStatus NewStatus, const FString& Message)
{
	if (NewStatus == Status && Message == StatusMessage) return;
	Status = NewStatus;
	StatusMessage = Message;
	OnStatusChanged.Broadcast(NewStatus, Message);
}

void UHeadshotSubsystem::SetSource(EHeadshotSource NewSource, const FString& Message)
{
	if (NewSource == Source) return;
	Source = NewSource;
	OnSourceChanged.Broadcast(NewSource, Message);
}

// (A centre is kept per camera and field of view: the library refuses one taken at another field of view, and one
// from another camera would be wrong even if taken. Hashed, since a camera's id may hold what an ini key cannot.)
FString UHeadshotSubsystem::CentreKey() const
{
	const FTCHARToUTF8 Id(*OpenCamera);
	FMD5 Hash;
	Hash.Update(reinterpret_cast<const uint8*>(Id.Get()), Id.Length());
	uint8 Digest[16];
	Hash.Final(Digest);
	return FString::Printf(TEXT("%s@%s"), *BytesToHex(Digest, 16), *FString::SanitizeFloat(FovDeg));
}

TStatId UHeadshotSubsystem::GetStatId() const
{
	RETURN_QUICK_DECLARE_CYCLE_STAT(UHeadshotSubsystem, STATGROUP_Tickables);
}

ETickableTickType UHeadshotSubsystem::GetTickableTickType() const
{
	// (The class default object never ticks.)
	return HasAnyFlags(RF_ClassDefaultObject) ? ETickableTickType::Never : ETickableTickType::Conditional;
}
