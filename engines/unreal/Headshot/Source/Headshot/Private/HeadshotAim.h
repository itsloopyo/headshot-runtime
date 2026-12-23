// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

#pragma once

#include "Camera/CameraTypes.h"
#include "CollisionQueryParams.h"
#include "CoreMinimal.h"
#include "Engine/HitResult.h"
#include "Engine/World.h"

namespace HeadshotAim
{
// Turns and moves a view by the head's offset, in the view's own space.
inline void ApplyOffset(FMinimalViewInfo& View, const FTransform& Offset)
{
	const FQuat Rotation = View.Rotation.Quaternion();
	View.Location += Rotation.RotateVector(Offset.GetLocation());
	View.Rotation = (Rotation * Offset.GetRotation()).Rotator();
}

// How far a line from From along Direction goes before it hits something that blocks Channel, up to Range, passing
// through Ignored.
inline double Distance(const UWorld& World, const FVector& From, const FVector& Direction, double Range, ECollisionChannel Channel, const AActor* Ignored)
{
	FHitResult Hit;
	const FCollisionQueryParams Params(SCENE_QUERY_STAT(HeadshotAim), false, Ignored);
	return World.LineTraceSingleByChannel(Hit, From, From + Direction * Range, Channel, Params) ? Hit.Distance : Range;
}
}
