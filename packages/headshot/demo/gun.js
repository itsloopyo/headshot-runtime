// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// Where the shooter's gun is, in metres in the frame of the aim: its barrel is GUN_SIDE right of
// the eye and GUN_DROP below at the hip, and SIGHTS_DROP below with the sights up, where the eye
// looks through the middle of the red dot sight. MUZZLE is how far forward of the eye the barrel
// ends.
export const GUN_SIDE = 0.15, GUN_DROP = -0.155, SIGHTS_DROP = -0.072, MUZZLE = -0.86;
// How close to the eye the gun's back end is, and the nearest the picture is drawn.
export const GUN_BACK = -0.2, NEAR = 0.04;
// How far the eye may lean in towards the gun with the sights up: short of its back end by the
// near plane, the most a round slides and tips the gun back, and half a centimetre.
export const EYE_RELIEF = -GUN_BACK - NEAR - 0.03 - 0.01;
