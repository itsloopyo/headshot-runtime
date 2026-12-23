// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

#include "SHeadshotLockOn.h"

#include "HeadshotLockOnWords.h"

#include "Brushes/SlateRoundedBoxBrush.h"
#include "Fonts/FontMeasure.h"
#include "Framework/Application/SlateApplication.h"
#include "Rendering/DrawElements.h"
#include "Styling/CoreStyle.h"

namespace HeadshotLockOn
{
// A lock waited for this long is shown. (A centre kept for the camera is taken up within it.)
constexpr float ShowAfter = 0.4f;
// How long the locked words show.
constexpr float LockedOnFor = 0.7f;
// A head seen this long with no lock is shown the hint.
constexpr float StuckAfter = 6.f;
// A head lost for less than this is not told of, so that a flicker does not change the words.
constexpr float LostAfter = 0.5f;
}

void SHeadshotLockOn::Construct(const FArguments&)
{
	SetCanTick(false);
	ForceVolatile(true);
	SetVisibility(EVisibility::Collapsed);
}

void SHeadshotLockOn::Step(float DeltaTime, bool bWaiting, float LockOn, bool bTracking, const FHeadshotLockOnText& Text, const FText& Hint, const FString& Language)
{
	using namespace HeadshotLockOn;
	if (Own[0].IsEmpty() || OwnLanguage != Language)
	{
		const FHeadshotLockOnWords& Words = HeadshotLockOnWordsFor(Language);
		Own[0] = FText::FromString(Words.Looking);
		Own[1] = FText::FromString(Words.LookingMore);
		Own[2] = FText::FromString(Words.Still);
		Own[3] = FText::FromString(Words.Locked);
		OwnLanguage = Language;
	}
	const auto Or = [this](const FText& Given, int32 I) { return Given.IsEmpty() ? Own[I] : Given; };
	if (bWaiting)
	{
		bLocked = false;
		Waited += DeltaTime;
		if (!bShown && Waited < ShowAfter) return;
		bShown = true;
		SetVisibility(EVisibility::HitTestInvisible);
		Near = LockOn;
		Lost = bTracking ? 0.f : FMath::Min(Lost, LostAfter) + DeltaTime;
		if (bTracking) Seen += DeltaTime;
		const bool bLooking = Lost >= LostAfter;
		Title = bLooking ? Or(Text.Looking, 0) : Or(Text.Still, 2);
		More = bLooking ? Or(Text.LookingMore, 1) : Seen > StuckAfter ? Hint : FText::GetEmpty();
	}
	else if (bShown && LockOn == 1.f && LockedFor < LockedOnFor)
	{
		bLocked = true;
		LockedFor += DeltaTime;
		Title = Or(Text.Locked, 3);
		More = FText::GetEmpty();
	}
	else
	{
		Clear();
	}
}

void SHeadshotLockOn::Clear()
{
	bShown = bLocked = false;
	Near = Waited = Seen = LockedFor = 0;
	Lost = MAX_flt;
	SetVisibility(EVisibility::Collapsed);
}

int32 SHeadshotLockOn::OnPaint(const FPaintArgs&, const FGeometry& Geometry, const FSlateRect&, FSlateWindowElementList& Out, int32 Layer, const FWidgetStyle&, bool) const
{
	using namespace HeadshotLockOn;
	// (With no radius given, half its height: a circle.)
	static const FSlateRoundedBoxBrush Dot(FLinearColor::White);
	const FSlateBrush* White = FCoreStyle::Get().GetBrush("WhiteBrush");
	const FVector2f Size(Geometry.GetLocalSize());
	const FVector2f Middle = Size / 2.f;
	// (Laid out for a picture 720 high, and never too small to read.)
	const float U = FMath::Max(FMath::Min(Size.X, Size.Y) / 720.f, 0.5f);
	const auto Box = [&](const FSlateBrush* Brush, int32 At, FVector2f Centre, FVector2f Extent, const FLinearColor& Colour)
	{
		FSlateDrawElement::MakeBox(Out, At, Geometry.ToPaintGeometry(Extent, FSlateLayoutTransform(Centre - Extent / 2.f)), Brush, ESlateDrawEffect::None, Colour);
	};
	if (!bLocked) Box(White, Layer, Middle, Size, Backdrop);
	const float Reach = 66 * U * (bLocked ? 0.5f : 1.4f - 0.8f * Near), Arm = Reach * 0.4f, Thick = 5 * U;
	for (const bool bEdge : { true, false })
	{
		const FVector2f Edge = bEdge ? FVector2f(3 * U, 3 * U) : FVector2f::ZeroVector;
		const FLinearColor Colour = bEdge ? FLinearColor(0, 0, 0, 0.6f) : bLocked ? Accent : Ink;
		for (const float X : { -1.f, 1.f })
		{
			for (const float Y : { -1.f, 1.f })
			{
				Box(White, Layer + (bEdge ? 1 : 2), Middle + FVector2f(X * (Reach - Arm / 2), Y * Reach), FVector2f(Arm + Thick, Thick) + Edge, Colour);
				Box(White, Layer + (bEdge ? 1 : 2), Middle + FVector2f(X * Reach, Y * (Reach - Arm / 2 - Thick / 2)), FVector2f(Thick, Arm) + Edge, Colour);
			}
		}
	}
	Box(&Dot, Layer + 2, Middle, FVector2f(12 * U, 12 * U), Accent);

	const TSharedRef<FSlateFontMeasure> Measure = FSlateApplication::Get().GetRenderer()->GetFontMeasureService();
	const auto Say = [&](const FText& Text, float Top, const ANSICHAR* Weight, float Pixels)
	{
		if (Text.IsEmpty()) return;
		// (A font's size is in points, 72 to the 96 dots of an inch. Words too long for the picture are drawn smaller.)
		float Points = Pixels * 0.75f;
		float Width = float(Measure->Measure(Text, FCoreStyle::GetDefaultFontStyle(Weight, Points)).X);
		if (Width > Size.X * 0.95f)
		{
			Points *= Size.X * 0.95f / Width;
			Width = float(Measure->Measure(Text, FCoreStyle::GetDefaultFontStyle(Weight, Points)).X);
		}
		const FSlateFontInfo Font = FCoreStyle::GetDefaultFontStyle(Weight, Points);
		const FVector2f At(Middle.X - Width / 2, Top);
		const FVector2f Room(Size.X, Pixels * 2);
		FSlateDrawElement::MakeText(Out, Layer + 1, Geometry.ToPaintGeometry(Room, FSlateLayoutTransform(At + FVector2f(1.5f * U, 1.5f * U))), Text, Font, ESlateDrawEffect::None, FLinearColor(0, 0, 0, 0.8f));
		FSlateDrawElement::MakeText(Out, Layer + 2, Geometry.ToPaintGeometry(Room, FSlateLayoutTransform(At)), Text, Font, ESlateDrawEffect::None, Ink);
	};
	Say(Title, Middle.Y + 108 * U, "Bold", 32 * U);
	Say(More, Middle.Y + 152 * U, "Regular", 19 * U);
	return Layer + 2;
}

