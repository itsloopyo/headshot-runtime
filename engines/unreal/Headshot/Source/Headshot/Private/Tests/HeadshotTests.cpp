// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// The plugin in Unreal, without a camera: the pose on Unreal's axes; a recording's frames pushed in through
// FHeadshotSession, with Unreal's own ONNX Runtime (the NNE plugin's) loaded in the same process, give the lines
// the tracker program gave for it (crates/headshot-native/tests/data/shake-golden.json); and a game instance's
// subsystem loads, goes from loading to off, leaves the view where it stood and by default levels the centre by the
// tilt it measures from frames pushed in; and the parts the crosshair's place is
// made of put it where the aim falls with the head turned, and the subsystem finds and traces the aim. The golden and
// the subsystem's tests open a session, so they run only with HEADSHOT_GOLDEN set (tools/unreal_plugin.py --test sets it); in a game's
// own test runs they say so and pass.
//
//     HEADSHOT_REPLAY_HCR=<the golden's clip, a .hcr that tools/record_hcr.py recorded> pixi run -e native unreal-test

#include "../HeadshotAim.h"
#include "../SHeadshotLockOn.h"
#include "Components/BoxComponent.h"
#include "Dom/JsonObject.h"
#include "Engine/CollisionProfile.h"
#include "Engine/Engine.h"
#include "Engine/GameInstance.h"
#include "Camera/PlayerCameraManager.h"
#include "Engine/LocalPlayer.h"
#include "GameFramework/Pawn.h"
#include "GameFramework/PlayerController.h"
#include "HAL/PlatformMisc.h"
#include "HAL/PlatformProcess.h"
#include "HAL/PlatformTime.h"
#include "HeadshotCameraModifier.h"
#include "HeadshotSession.h"
#include "HeadshotSubsystem.h"
#include "Misc/AutomationTest.h"
#include "Misc/FileHelper.h"
#include "Modules/ModuleManager.h"
#include "Serialization/JsonReader.h"
#include "Serialization/JsonSerializer.h"
#include "Interfaces/IPluginManager.h"
#include "Kismet/GameplayStatics.h"
#include "Misc/Paths.h"
#include "SceneView.h"
#if PLATFORM_WINDOWS
#include "Windows/WindowsHWrapper.h"
#endif

#if WITH_DEV_AUTOMATION_TESTS

namespace
{
constexpr EAutomationTestFlags Flags = EAutomationTestFlags::EditorContext | EAutomationTestFlags::ProductFilter;

double R3(double V)
{
	return FMath::RoundToDouble(V * 1000.0) / 1000.0;
}

uint32 BigEndian32(const uint8* P)
{
	return (uint32(P[0]) << 24) | (uint32(P[1]) << 16) | (uint32(P[2]) << 8) | uint32(P[3]);
}

// Whether the tests that open a session are asked for here.
bool Asked(FAutomationTestBase& Test)
{
	if (!FPlatformMisc::GetEnvironmentVariable(TEXT("HEADSHOT_GOLDEN")).IsEmpty()) return true;
	Test.AddInfo(TEXT("not run: HEADSHOT_GOLDEN is not set (tools/unreal_plugin.py --test runs it)"));
	return false;
}
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FHeadshotAxesTest, "Headshot.Axes", Flags)

bool FHeadshotAxesTest::RunTest(const FString&)
{
	auto Pose = [](double X, double Y, double Z, double Yaw, double Pitch, double Roll)
	{
		FHeadshotPose P;
		P.X = X;
		P.Y = Y;
		P.Z = Z;
		P.Yaw = Yaw;
		P.Pitch = Pitch;
		P.Roll = Roll;
		return P.ToView();
	};
	auto Near = [this](const FVector& Want, const FVector& Got, const TCHAR* What)
	{
		TestTrue(FString::Printf(TEXT("%s: want %s, got %s"), What, *Want.ToString(), *Got.ToString()), Want.Equals(Got, 1e-4));
	};
	// Yaw 30: the view (X) turns toward +Y, right. Pitch 20: toward +Z, up. Roll 10: up leans toward -Y, left.
	// Sway 5 cm: left. Heave 3 cm: up. Surge 4 cm: back from the screen.
	Near(FVector(0.8660254, 0.5, 0), Pose(0, 0, 0, 30, 0, 0).GetRotation().GetForwardVector(), TEXT("yaw 30"));
	Near(FVector(0.9396926, 0, 0.3420201), Pose(0, 0, 0, 0, 20, 0).GetRotation().GetForwardVector(), TEXT("pitch 20"));
	Near(FVector(0, -0.1736482, 0.9848077), Pose(0, 0, 0, 0, 0, 10).GetRotation().GetUpVector(), TEXT("roll 10"));
	Near(FVector(-4, -5, 3), Pose(5, 3, 4, 0, 0, 0).GetLocation(), TEXT("x 5, y 3, z 4"));
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FHeadshotLockOnTest, "Headshot.LockOn", Flags)

bool FHeadshotLockOnTest::RunTest(const FString&)
{
	const TSharedRef<SHeadshotLockOn> Screen = SNew(SHeadshotLockOn);
	const FText Hint = FText::FromString(TEXT("Or press R."));
	const FHeadshotLockOnText Text;
	Screen->Step(0.3f, true, 0, false, Text, Hint, TEXT("en-GB"));
	TestFalse(TEXT("a lock waited for a moment is not shown"), Screen->bShown);
	Screen->Step(0.3f, true, 0, false, Text, Hint, TEXT("en-GB"));
	TestTrue(TEXT("then it is"), Screen->bShown);
	TestEqual(TEXT("no head"), Screen->Title.ToString(), FString(TEXT("Looking for your face")));
	Screen->Step(0.1f, true, 0.4f, true, Text, Hint, TEXT("en-GB"));
	TestEqual(TEXT("a head seen"), Screen->Title.ToString(), FString(TEXT("Hold still and look at the dot")));
	TestTrue(TEXT("with no hint yet"), Screen->More.IsEmpty() && Screen->Near == 0.4f);
	Screen->Step(0.4f, true, 0.4f, false, Text, Hint, TEXT("en-GB"));
	TestEqual(TEXT("a flicker of the head changes no words"), Screen->Title.ToString(), FString(TEXT("Hold still and look at the dot")));
	Screen->Step(0.2f, true, 0, false, Text, Hint, TEXT("en-GB"));
	TestEqual(TEXT("a head gone does"), Screen->Title.ToString(), FString(TEXT("Looking for your face")));
	Screen->Step(6.1f, true, 0.2f, true, Text, Hint, TEXT("en-GB"));
	TestEqual(TEXT("the hint"), Screen->More.ToString(), Hint.ToString());
	Screen->Step(0.1f, false, 1, true, Text, Hint, TEXT("en-GB"));
	TestTrue(TEXT("locked on"), Screen->bShown && Screen->bLocked);
	TestEqual(TEXT("and says so"), Screen->Title.ToString(), FString(TEXT("Tracking")));
	Screen->Step(0.7f, false, 1, true, Text, Hint, TEXT("en-GB"));
	Screen->Step(0.1f, false, 1, true, Text, Hint, TEXT("en-GB"));
	TestFalse(TEXT("and gone"), Screen->bShown);
	Screen->Step(0.1f, false, 1, true, Text, Hint, TEXT("en-GB"));
	TestFalse(TEXT("a tracker with a centre shows nothing"), Screen->bShown);
		const FText NoHint;
	for (const TPair<const TCHAR*, const TCHAR*>& Case : TArray<TPair<const TCHAR*, const TCHAR*>>{
			{ TEXT("de-AT"), TEXT("Dein Gesicht wird gesucht") }, { TEXT("pt_BR"), TEXT("Procurando seu rosto") },
			{ TEXT("zh-Hant"), TEXT("\u6b63\u5728\u5c0b\u627e\u4f60\u7684\u81c9") }, { TEXT("zh-Hans"), TEXT("\u6b63\u5728\u5bfb\u627e\u4f60\u7684\u8138") },
			{ TEXT("xx"), TEXT("Looking for your face") } })
	{
		Screen->Clear();
		Screen->Step(0.5f, true, 0, false, Text, NoHint, Case.Key);
		TestEqual(FString::Printf(TEXT("the words for %s"), Case.Key), Screen->Title.ToString(), FString(Case.Value));
	}
	FHeadshotLockOnText Given;
	Given.Looking = FText::FromString(TEXT("Wo bist du?"));
	Screen->Clear();
	Screen->Step(0.5f, true, 0, false, Given, NoHint, TEXT("de"));
	TestEqual(TEXT("words given win"), Screen->Title.ToString(), FString(TEXT("Wo bist du?")));
	TestEqual(TEXT("and the rest are the language's"), Screen->More.ToString(), FString(TEXT("Achte darauf, dass die Kamera dich sehen kann.")));
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FHeadshotGoldenTest, "Headshot.Golden", Flags)

bool FHeadshotGoldenTest::RunTest(const FString&)
{
	if (!Asked(*this)) return true;
	constexpr int32 GapMs = 230;
	constexpr int32 Frames = 89;

	// (Unreal's own ONNX Runtime first, as a game with NNE on has it.)
	TestTrue(TEXT("the NNE plugin's ONNX Runtime loads"), FModuleManager::Get().LoadModule(TEXT("NNERuntimeORT")) != nullptr);

	FString Why;
	if (!TestTrue(FString::Printf(TEXT("the engine library: %s"), *Why), FHeadshotSession::Available(Why))) return false;
	const FString ClipPath = FPlatformMisc::GetEnvironmentVariable(TEXT("HEADSHOT_REPLAY_HCR"));
	const FString GoldenPath = FPlatformMisc::GetEnvironmentVariable(TEXT("HEADSHOT_GOLDEN"));
	TArray<uint8> Clip;
	if (!TestTrue(FString::Printf(TEXT("HEADSHOT_REPLAY_HCR names a .hcr clip: %s"), *ClipPath), FFileHelper::LoadFileToArray(Clip, *ClipPath))) return false;
	FString GoldenText;
	if (!TestTrue(FString::Printf(TEXT("HEADSHOT_GOLDEN names the golden: %s"), *GoldenPath), FFileHelper::LoadFileToString(GoldenText, *GoldenPath))) return false;
	TSharedPtr<FJsonObject> Golden;
	if (!TestTrue(TEXT("the golden parses"), FJsonSerializer::Deserialize(TJsonReaderFactory<>::Create(GoldenText), Golden) && Golden.IsValid())) return false;
	const TArray<TSharedPtr<FJsonValue>>& Want = Golden->GetArrayField(TEXT("frames"));

	if (!TestTrue(TEXT("a .hcr clip"), Clip.Num() >= 16 && BigEndian32(Clip.GetData()) == 0x48435231)) return false;
	const int32 W = int32(BigEndian32(Clip.GetData() + 8));
	const int32 H = int32(BigEndian32(Clip.GetData() + 12));
	if (!TestTrue(TEXT("the clip holds its frames"), Clip.Num() >= 16 + Frames * (16 + W * H))) return false;

	FHeadshotSession Session;
	// (The tracker program's golden was made with the camera's tilt unmeasured.)
	const int32 Opened = Session.Open(0, HEADSHOT_BACKEND_DEFAULT, false, HEADSHOT_POSE_READS_DEFAULT, HEADSHOT_CAMERA_TILT_OFF);
	if (!TestEqual(FString::Printf(TEXT("open: %s"), *Session.LastError()), Opened, HEADSHOT_OK)) return false;
	// A response set and taken back: the poses below are one to one with the head, as the golden's.
	TestEqual(TEXT("a response"), Session.SetResponse(HEADSHOT_AXIS_YAW, 2, false, { FVector2D(30, 90) }, { FVector2D(20, 40) }), HEADSHOT_OK);
	TestEqual(TEXT("a response taken back"), Session.SetResponse(HEADSHOT_AXIS_YAW, 1, true, {}, {}), HEADSHOT_OK);
	TestEqual(TEXT("a preset"), Session.SetResponsePreset(TEXT("cockpit")), HEADSHOT_OK);
	TestEqual(TEXT("the even preset"), Session.SetResponsePreset(TEXT("even")), HEADSHOT_OK);
	TestEqual(TEXT("an OpenTrack sender's poses shaped"), Session.SetOpenTrackResponse(true), HEADSHOT_OK);
	TestEqual(TEXT("a preset there is not"), Session.SetResponsePreset(TEXT("nope")), HEADSHOT_ERR_ARGUMENT);
	TestEqual(TEXT("a sensitivity of 9"), Session.SetResponse(HEADSHOT_AXIS_YAW, 9, true, {}, {}), HEADSHOT_ERR_ARGUMENT);
	const double Until = FPlatformTime::Seconds() + 60;
	FHeadshotEvent Event;
	bool bReady = false;
	while (!bReady && FPlatformTime::Seconds() < Until)
	{
		if (Session.NextEvent(Event) == 1)
		{
			if (!TestNotEqual(FString::Printf(TEXT("the session failed: %s"), *Event.Message), Event.Type, HEADSHOT_EVENT_FAILED)) return false;
			bReady = Event.Type == HEADSHOT_EVENT_READY;
		}
		else
		{
			FPlatformProcess::Sleep(0.005f);
		}
	}
	if (!TestTrue(TEXT("ready within a minute"), bReady)) return false;
	TestEqual(TEXT("smoothing off"), Session.SetSmoothing(TEXT("off"), 0, 0, 0), HEADSHOT_OK);

	struct FFrame
	{
		bool bTracking;
		FString Centre;
		bool bKept;
		bool bHasPose;
		FHeadshotPose Pose;
	};
	TArray<FFrame> Got;
	FString KeptFirst;
	int32 Refused = 0;
	const double Began = FPlatformTime::Seconds();
	const int64 T0 = FHeadshotSession::NowNs();
	bool bCentred = false;
	for (int32 I = 0; I < Frames; ++I)
	{
		const uint8* Luma = Clip.GetData() + 16 + I * (16 + W * H) + 16;
		const double Wait = Began + GapMs * I / 1000.0 - FPlatformTime::Seconds();
		if (Wait > 0) FPlatformProcess::Sleep(float(Wait));
		FHeadshotPoll P;
		Session.Poll(P);
		const uint64 ReadBefore = P.FramesRead;
		const int32 Pushed = Session.PushFrame(Luma, W, W, H, T0 + int64(GapMs) * 1000000 * I);
		TestEqual(FString::Printf(TEXT("push: %s"), *Session.LastError()), Pushed, HEADSHOT_OK);
		const double Read = FPlatformTime::Seconds() + 10;
		Session.Poll(P);
		while (P.FramesRead == ReadBefore && FPlatformTime::Seconds() < Read)
		{
			FPlatformProcess::Sleep(0.002f);
			Session.Poll(P);
		}
		FString Centre;
		bool bKept = false;
		while (Session.NextEvent(Event) == 1)
		{
			switch (Event.Type)
			{
			case HEADSHOT_EVENT_CENTRE_TAKEN:
				Centre = TEXT("taken");
				bKept = true;
				if (KeptFirst.IsEmpty())
				{
					const int32 Length = Session.Kept(KeptFirst);
					TestTrue(FString::Printf(TEXT("a kept centre: %s"), *Session.LastError()), Length > 0);
				}
				break;
			case HEADSHOT_EVENT_CENTRE_MISSED:
				Centre = TEXT("missed");
				break;
			case HEADSHOT_EVENT_CENTRE_REFUSED:
				++Refused;
				break;
			default:
				AddError(FString::Printf(TEXT("an event the test does not expect: %d %s"), Event.Type, *Event.Message));
			}
		}
		if (P.FramesRead == ReadBefore) continue;
		bCentred |= Centre == TEXT("taken");
		TestEqual(FString::Printf(TEXT("frame %d: LockOn %f is 1 with a centre"), Got.Num(), P.LockOn), P.LockOn == 1.f, bCentred);
		Got.Add({ P.bTracking, Centre, bKept, P.bHasPose, P.Pose });
		switch (Got.Num())
		{
		case 10:
		case 45:
			TestEqual(TEXT("recenter"), Session.Recenter(), HEADSHOT_OK);
			break;
		case 35:
			TestEqual(TEXT("fov 62"), Session.SetFov(62), HEADSHOT_OK);
			bCentred = false;
			break;
		case 55:
			TestEqual(TEXT("set the kept centre"), Session.SetCentre(KeptFirst), HEADSHOT_OK);
			break;
		default:
			break;
		}
	}
	FPlatformProcess::Sleep(0.3f);
	while (Session.NextEvent(Event) == 1) Refused += Event.Type == HEADSHOT_EVENT_CENTRE_REFUSED;
	Session.Close();
	TestEqual(TEXT("one kept centre refused at the wrong field of view"), Refused, 1);

	TestEqual(TEXT("frames read, as the tracker program read them"), Got.Num(), Want.Num());
	for (int32 I = 0; I < FMath::Min(Got.Num(), Want.Num()); ++I)
	{
		const FFrame& G = Got[I];
		const TSharedPtr<FJsonObject> E = Want[I]->AsObject();
		const TSharedPtr<FJsonObject>* WantPose = nullptr;
		const bool bWantPose = E->TryGetObjectField(TEXT("pose"), WantPose);
		FString WantCentre;
		E->TryGetStringField(TEXT("centre"), WantCentre);
		bool bSame = G.bTracking == E->GetBoolField(TEXT("tracking")) && G.Centre == WantCentre && G.bKept == E->GetBoolField(TEXT("kept")) && G.bHasPose == bWantPose;
		if (bSame && G.bHasPose)
		{
			const FJsonObject& WP = **WantPose;
			const double Values[] = { G.Pose.X, G.Pose.Y, G.Pose.Z, G.Pose.Yaw, G.Pose.Pitch, G.Pose.Roll };
			const TCHAR* Names[] = { TEXT("x"), TEXT("y"), TEXT("z"), TEXT("yaw"), TEXT("pitch"), TEXT("roll") };
			for (int32 K = 0; K < 6; ++K) bSame = bSame && FMath::Abs(R3(Values[K]) - WP.GetNumberField(Names[K])) <= 0.002;
			bSame = bSame && G.Pose.bRecentered == WP.GetBoolField(TEXT("recentered"));
		}
		TestTrue(FString::Printf(TEXT("frame %d as the tracker program wrote it"), I), bSame);
	}
	AddInfo(FString::Printf(TEXT("%d frames as the tracker program read them"), Got.Num()));
#if PLATFORM_WINDOWS
	// (Both onnxruntime.dll files loaded at once, each from its own folder: this plugin's never stood in for NNE's,
	// nor NNE's for this one's.)
	const FString Nne = FPaths::ConvertRelativePathToFull(FPaths::Combine(IPluginManager::Get().FindPlugin(TEXT("NNERuntimeORT"))->GetBaseDir(), TEXT("Binaries/ThirdParty/Onnxruntime/Win64/onnxruntime.dll")));
	const FString Ours = FPaths::ConvertRelativePathToFull(FPaths::Combine(IPluginManager::Get().FindPlugin(TEXT("Headshot"))->GetBaseDir(), TEXT("Binaries/ThirdParty/Headshot/Win64/onnxruntime.dll")));
	const HMODULE NneModule = GetModuleHandleW(*Nne.Replace(TEXT("/"), TEXT("\\")));
	const HMODULE OurModule = GetModuleHandleW(*Ours.Replace(TEXT("/"), TEXT("\\")));
	TestTrue(FString::Printf(TEXT("NNE's ONNX Runtime is loaded: %s"), *Nne), NneModule != nullptr);
	TestTrue(FString::Printf(TEXT("this plugin's ONNX Runtime is loaded: %s"), *Ours), OurModule != nullptr);
	TestTrue(TEXT("they are two libraries"), NneModule != OurModule);
#endif
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FHeadshotSubsystemTest, "Headshot.Subsystem", Flags)

bool FHeadshotSubsystemTest::RunTest(const FString&)
{
	if (!Asked(*this)) return true;
	UGameInstance* Game = NewObject<UGameInstance>(GEngine);
	Game->InitializeStandalone();
	UHeadshotSubsystem* Headshot = Game->GetSubsystem<UHeadshotSubsystem>();
	if (!TestNotNull(TEXT("the subsystem"), Headshot)) return false;
	TArray<EHeadshotStatus> Seen{ Headshot->GetStatus() };
	const double Until = FPlatformTime::Seconds() + 60;
	while (Headshot->GetStatus() != EHeadshotStatus::Off && Headshot->GetStatus() != EHeadshotStatus::Failed && Headshot->GetStatus() != EHeadshotStatus::Unavailable && FPlatformTime::Seconds() < Until)
	{
		Headshot->Tick(0.016f);
		if (Seen.Last() != Headshot->GetStatus()) Seen.Add(Headshot->GetStatus());
		FPlatformProcess::Sleep(0.02f);
	}
	TestEqual(FString::Printf(TEXT("loading, then off: %s"), *Headshot->GetStatusMessage()), Seen, TArray<EHeadshotStatus>{ EHeadshotStatus::Loading, EHeadshotStatus::Off });
	TestTrue(TEXT("nothing moves with tracking off"), Headshot->GetViewOffset().Equals(FTransform::Identity));
	TestTrue(TEXT("the Headshot Model Licence beside the models"), FPaths::FileExists(FPaths::Combine(IPluginManager::Get().FindPlugin(TEXT("Headshot"))->GetBaseDir(), TEXT("Models/headshot/LICENSE"))));
	TestTrue(TEXT("GeoCalib's licence beside its net"), FPaths::FileExists(FPaths::Combine(IPluginManager::Get().FindPlugin(TEXT("Headshot"))->GetBaseDir(), TEXT("Models/geocalib/LICENSE"))));

	// Frames pushed in through the subsystem's session, opened with the camera's tilt on: a centre taken, then
	// levelled once the tilt is measured, with the subsystem taking the session's events each tick.
	const FString ClipPath = FPlatformMisc::GetEnvironmentVariable(TEXT("HEADSHOT_REPLAY_HCR"));
	TArray<uint8> Clip;
	if (TestTrue(FString::Printf(TEXT("HEADSHOT_REPLAY_HCR names a .hcr clip: %s"), *ClipPath), FFileHelper::LoadFileToArray(Clip, *ClipPath) && Clip.Num() >= 16))
	{
		const int32 W = int32(BigEndian32(Clip.GetData() + 8));
		const int32 H = int32(BigEndian32(Clip.GetData() + 12));
		const int32 Count = FMath::Min(int32(BigEndian32(Clip.GetData() + 4)), int32((Clip.Num() - 16) / (16 + int64(W) * H)));
		FString Kept;
		// (The clip again from its start once it ends: the tilt is measured behind every other
		// thread, which on a busy machine has taken over a minute.)
		for (int32 I = 0; Count > 0 && I < 1500 && !Kept.StartsWith(TEXT("{\"version\":4,")); ++I)
		{
			const uint8* Luma = Clip.GetData() + 16 + int64(I % Count) * (16 + W * H) + 16;
			TestEqual(TEXT("push"), Headshot->Session().PushFrame(Luma, W, W, H, FHeadshotSession::NowNs()), HEADSHOT_OK);
			if (I == 10) Headshot->Recenter();
			FPlatformProcess::Sleep(0.1f);
			Headshot->Tick(0.1f);
			Headshot->Session().Kept(Kept);
		}
		TestTrue(FString::Printf(TEXT("the centre levelled: %s"), *Kept), Kept.StartsWith(TEXT("{\"version\":4,")));
	}
	UWorld* World = Game->GetWorld();
	Game->Shutdown();
	// (Shutdown leaves the world and its context InitializeStandalone made.)
	GEngine->DestroyWorldContext(World);
	World->DestroyWorld(false);
	// (A session still open would refuse this one as busy.)
	FHeadshotSession Next;
	const int32 Opened = Next.Open();
	TestEqual(FString::Printf(TEXT("the subsystem's session was freed: %s"), *Next.LastError()), Opened, HEADSHOT_OK);
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FHeadshotReticleTest, "Headshot.Reticle", Flags)

// GetAimScreenPosition's parts without a player, whose projection needs a game viewport, which the editor's test run
// has none of: the modifier keeping the view it is handed, the aim's line passing the pawn to a wall, and the point it
// stops at seen through the aim turned and moved by the head, as the modifier moves the view. The aim looks down +X
// from the origin; the wall's face is 490 cm off, the pawn's 80 cm.
bool FHeadshotReticleTest::RunTest(const FString&)
{
	UHeadshotCameraModifier* Modifier = NewObject<UHeadshotCameraModifier>();
	FMinimalViewInfo Handed;
	Handed.Location = FVector(1, 2, 3);
	Handed.Rotation = FRotator(10, 20, 30);
	FVector AimLocation;
	FRotator AimRotation;
	TestFalse(TEXT("no aim before the modifier is handed a view"), Modifier->GetAim(AimLocation, AimRotation));
	Modifier->ModifyCamera(0.016f, Handed);
	TestTrue(TEXT("the modifier keeps the view it is handed"), Modifier->GetAim(AimLocation, AimRotation) && AimLocation == Handed.Location && AimRotation == Handed.Rotation);

	UWorld* World = UWorld::CreateWorld(EWorldType::Game, false);
	auto Box = [World](const FVector& At, const FVector& Extent)
	{
		AActor* Actor = World->SpawnActor<AActor>();
		UBoxComponent* Shape = NewObject<UBoxComponent>(Actor);
		Shape->SetBoxExtent(Extent);
		Shape->SetCollisionProfileName(UCollisionProfile::BlockAll_ProfileName);
		Actor->SetRootComponent(Shape);
		Shape->SetWorldLocation(At);
		Shape->RegisterComponent();
		return Actor;
	};
	Box(FVector(500, 0, 0), FVector(10, 1000, 1000));
	AActor* Pawn = Box(FVector(100, 0, 0), FVector(20, 20, 20));
	constexpr double Range = 100000;
	const double ToWall = HeadshotAim::Distance(*World, FVector::ZeroVector, FVector::ForwardVector, Range, ECC_Visibility, Pawn);
	TestTrue(FString::Printf(TEXT("the aim's line passes the pawn and stops at the wall: %f"), ToWall), FMath::IsNearlyEqual(ToWall, 490.0, 0.01));
	const double ToPawn = HeadshotAim::Distance(*World, FVector::ZeroVector, FVector::ForwardVector, Range, ECC_Visibility, nullptr);
	TestTrue(FString::Printf(TEXT("and stops at the pawn when it is not passed: %f"), ToPawn), FMath::IsNearlyEqual(ToPawn, 80.0, 0.01));
	const double ToNothing = HeadshotAim::Distance(*World, FVector::ZeroVector, FVector::BackwardVector, Range, ECC_Visibility, Pawn);
	TestEqual(TEXT("with nothing hit it goes the range"), ToNothing, Range);
	World->DestroyWorld(false);

	// A 400 by 200 picture, 90 degrees across: 200 pixels from the middle to the side for 45 degrees, up as across.
	FMinimalViewInfo Aim;
	Aim.FOV = 90;
	Aim.AspectRatio = 2;
	const FIntRect Picture(0, 0, 400, 200);
	const FVector2D Middle(200, 100);
	const FVector Point(ToWall, 0, 0);
	auto Seen = [&](const FHeadshotPose& Head, FVector2D& At, FVector2D& Want)
	{
		FMinimalViewInfo View = Aim;
		HeadshotAim::ApplyOffset(View, Head.ToView());
		const FVector Local = View.Rotation.UnrotateVector(Point - View.Location);
		Want = Middle + 200 * FVector2D(Local.Y / Local.X, -Local.Z / Local.X);
		FMatrix ViewMatrix, Projection, ViewProjection;
		UGameplayStatics::GetViewProjectionMatrix(View, ViewMatrix, Projection, ViewProjection);
		return FSceneView::ProjectWorldToScreen(Point, Picture, ViewProjection, At);
	};
	FHeadshotPose Head;
	FVector2D At, Want;
	TestTrue(TEXT("with the head still the aim's point is in view"), Seen(Head, At, Want));
	TestTrue(FString::Printf(TEXT("and in the middle: %s"), *At.ToString()), At.Equals(Middle, 0.5));
	Head.Yaw = 20;
	Head.Pitch = 10;
	Head.X = 5;
	TestTrue(TEXT("turned and leant, the aim's point is in view"), Seen(Head, At, Want));
	TestTrue(FString::Printf(TEXT("where it falls in the head's view: %s, want %s"), *At.ToString(), *Want.ToString()), At.Equals(Want, 0.5));
	TestTrue(FString::Printf(TEXT("and that is away from the middle: %s"), *At.ToString()), FMath::Abs(At.X - Middle.X) > 20 && FMath::Abs(At.Y - Middle.Y) > 10);
	Head = FHeadshotPose();
	Head.Yaw = 120;
	TestFalse(TEXT("turned past 90 degrees the aim's point is behind the view"), Seen(Head, At, Want));
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FHeadshotAimTest, "Headshot.Aim", Flags)

// The subsystem's aim with a local player and its camera manager but no viewport: the camera manager's view with no
// modifier, the view the modifier was handed once there is one, and the line along it traced only once the game has
// asked where the aim falls and while the head moves the view, passing the player's pawn to a wall. The subsystem
// opens a session as it starts, so this runs with the golden.
bool FHeadshotAimTest::RunTest(const FString&)
{
	if (!Asked(*this)) return true;
	UGameInstance* Game = NewObject<UGameInstance>(GEngine);
	Game->InitializeStandalone();
	UHeadshotSubsystem* Headshot = Game->GetSubsystem<UHeadshotSubsystem>();
	if (!TestNotNull(TEXT("the subsystem"), Headshot)) return false;
	UWorld* World = Game->GetWorld();
	auto Box = [World](AActor* Actor, const FVector& At, const FVector& Extent)
	{
		UBoxComponent* Shape = NewObject<UBoxComponent>(Actor);
		Shape->SetBoxExtent(Extent);
		Shape->SetCollisionProfileName(UCollisionProfile::BlockAll_ProfileName);
		Actor->SetRootComponent(Shape);
		Shape->SetWorldLocation(At);
		Shape->RegisterComponent();
	};
	Box(World->SpawnActor<AActor>(), FVector(500, 0, 0), FVector(10, 1000, 1000));
	APawn* Pawn = World->SpawnActor<APawn>();
	Box(Pawn, FVector(100, 50, 0), FVector(20, 20, 20));
	APlayerController* Player = World->SpawnActor<APlayerController>();
	Player->SetPawn(Pawn);
	// (A world that has not begun play spawns no camera manager for its player controllers.)
	Player->PlayerCameraManager = World->SpawnActor<APlayerCameraManager>();
	Player->PlayerCameraManager->InitializeFor(Player);
	ULocalPlayer* Local = NewObject<ULocalPlayer>(GEngine);
	Local->PlayerController = Player;
	Game->AddLocalPlayer(Local, FPlatformUserId::CreateFromInternalId(0));

	APlayerController* Found = nullptr;
	FVector From;
	FRotator Rotation;
	TestTrue(TEXT("with no modifier, the aim is the camera manager's view"), Headshot->Aim(Found, From, Rotation) && Found == Player && From == Player->PlayerCameraManager->GetCameraLocation());
	Headshot->PutModifier();
	TestTrue(TEXT("the modifier is put on the player's camera"), Headshot->Modifier.IsValid());
	// (The modifier is handed a view half a metre to the side of the camera manager's, which it did not place.)
	FMinimalViewInfo Handed;
	Handed.Location = FVector(0, 50, 0);
	if (Headshot->Modifier.IsValid()) Headshot->Modifier->ModifyCamera(0.016f, Handed);
	TestTrue(TEXT("then the view the modifier was handed"), Headshot->Aim(Found, From, Rotation) && From == FVector(0, 50, 0) && Rotation == FRotator::ZeroRotator);

	FHeadshotPose Turned;
	Turned.Yaw = 20;
	Headshot->ViewOffset = Turned.ToView();
	Headshot->TraceAim();
	TestFalse(TEXT("no line is traced before the game asks where the aim falls"), Headshot->bAimTraced);
	FVector2D Screen;
	TestFalse(TEXT("with no viewport there is no screen position"), Headshot->GetAimScreenPosition(Screen));
	Headshot->ViewOffset = FTransform::Identity;
	Headshot->TraceAim();
	TestFalse(TEXT("nor while the head does not move the view"), Headshot->bAimTraced);
	Headshot->ViewOffset = Turned.ToView();
	Headshot->TraceAim();
	TestTrue(TEXT("with the head turned it is traced"), Headshot->bAimTraced);
	TestTrue(FString::Printf(TEXT("passing the player's pawn to the wall: %f"), Headshot->AimDistance), FMath::IsNearlyEqual(Headshot->AimDistance, 490.0, 0.01));

	Local->PlayerController = nullptr;
	Game->RemoveLocalPlayer(Local);
	Game->Shutdown();
	// (Shutdown leaves the world and its context InitializeStandalone made.)
	GEngine->DestroyWorldContext(World);
	World->DestroyWorld(false);
	return true;
}

#endif
