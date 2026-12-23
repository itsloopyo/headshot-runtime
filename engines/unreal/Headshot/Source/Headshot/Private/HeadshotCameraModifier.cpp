// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

#include "HeadshotCameraModifier.h"

#include "Camera/PlayerCameraManager.h"
#include "Engine/GameInstance.h"
#include "HeadshotAim.h"
#include "HeadshotSubsystem.h"

bool UHeadshotCameraModifier::ModifyCamera(float DeltaTime, FMinimalViewInfo& InOutPOV)
{
	bHasAim = true;
	AimLocation = InOutPOV.Location;
	AimRotation = InOutPOV.Rotation;
	const UGameInstance* Game = CameraOwner ? CameraOwner->GetGameInstance() : nullptr;
	UHeadshotSubsystem* Headshot = Game ? Game->GetSubsystem<UHeadshotSubsystem>() : nullptr;
	if (!Headshot || !Headshot->bApplyToView) return false;
	Headshot->SampleView(DeltaTime);
	HeadshotAim::ApplyOffset(InOutPOV, Headshot->GetViewOffset());
	return false;
}

bool UHeadshotCameraModifier::GetAim(FVector& Location, FRotator& Rotation) const
{
	Location = AimLocation;
	Rotation = AimRotation;
	return bHasAim;
}
