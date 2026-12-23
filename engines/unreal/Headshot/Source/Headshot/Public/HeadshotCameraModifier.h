// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

#pragma once

#include "Camera/CameraModifier.h"
#include "CoreMinimal.h"
#include "HeadshotCameraModifier.generated.h"

// Turns and moves the view by UHeadshotSubsystem's offset, in the view's own space, after the camera manager has
// placed it. The subsystem adds it to the first local player's camera manager, at the last priority there is (a modifier
// goes in ahead of the first of the same or a later priority), so it runs after the camera shakes and the game's own
// modifiers, unless one of those was put on at that priority before it.
UCLASS()
class HEADSHOT_API UHeadshotCameraModifier : public UCameraModifier
{
	GENERATED_BODY()

public:
	UHeadshotCameraModifier() { Priority = 255; }

	virtual bool ModifyCamera(float DeltaTime, FMinimalViewInfo& InOutPOV) override;

	// The view the camera manager last handed over, before the head moved it: where the player aims. False before
	// the first.
	bool GetAim(FVector& Location, FRotator& Rotation) const;

private:
	bool bHasAim = false;
	FVector AimLocation = FVector::ZeroVector;
	FRotator AimRotation = FRotator::ZeroRotator;
};
