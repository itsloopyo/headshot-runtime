// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

package com.itsloopyo.headshot

/**
 * Which of a camera's formats to open, by crates/headshot's camera rule (the browser tracker and
 * the desktop's choose alike): rate before size, up to the tracker's rate, among pictures of at
 * least the camera's minimum size; then the size closest to the target at or under it.
 */
object HeadshotCamera {
    data class Format(val width: Int, val height: Int, val fps: Double)

    /** Whose minimum size applies: a webcam sits before the player, a phone may be across the room. */
    enum class Camera { WEBCAM, PHONE }

    /** The index of the format to open, or null for an empty list. Throws [IllegalArgumentException] for a negative size or a rate that is not finite. */
    fun chooseFormat(formats: List<Format>, camera: Camera): Int? =
        HeadshotCameraNative.chooseFormat(
            IntArray(formats.size) { formats[it].width },
            IntArray(formats.size) { formats[it].height },
            DoubleArray(formats.size) { formats[it].fps },
            camera == Camera.PHONE,
        ).takeIf { it >= 0 }
}

/** The native method of crates/headshot-jni's camera module. Use [HeadshotCamera]. */
internal object HeadshotCameraNative {
    init {
        System.loadLibrary("headshot_jni")
    }

    @JvmStatic external fun chooseFormat(widths: IntArray, heights: IntArray, fps: DoubleArray, phone: Boolean): Int
}
