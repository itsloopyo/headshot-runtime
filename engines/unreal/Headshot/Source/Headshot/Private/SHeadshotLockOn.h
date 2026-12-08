// SPDX-License-Identifier: MIT
// Copyright (c) 2026 itsloopyo

#pragma once

#include "CoreMinimal.h"
#include "Widgets/SLeafWidget.h"

// What the subsystem shows over the game while the tracker waits for its first centre: a mark to look at, and brackets
// that close in on it while the player keeps still. The subsystem makes it, steps it and puts it on the viewport. It
// takes no input. Its words are localizable texts in the namespace Headshot.
class SHeadshotLockOn : public SLeafWidget
{
public:
	SLATE_BEGIN_ARGS(SHeadshotLockOn) {}
	SLATE_END_ARGS()

	void Construct(const FArguments& Args);

	// One frame: waiting for a lock or not, with LockOn from 0 to 1.
	void Step(float DeltaTime, bool bWaiting, float LockOn, bool bTracking, const FText& Hint);
	void Clear();

	virtual int32 OnPaint(const FPaintArgs& Args, const FGeometry& Geometry, const FSlateRect& Culling, FSlateWindowElementList& Out, int32 Layer, const FWidgetStyle& Style, bool bParentEnabled) const override;
	virtual FVector2D ComputeDesiredSize(float) const override { return FVector2D::ZeroVector; }

	bool bShown = false;
	bool bLocked = false;
	float Near = 0;
	FText Title;
	FText More;

private:
	float Waited = 0;
	float Seen = 0;
	float Lost = MAX_flt;
	float LockedFor = 0;
};
