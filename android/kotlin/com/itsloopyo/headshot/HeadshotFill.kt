// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

package com.itsloopyo.headshot

/**
 * The poses drawn between camera frames (crates/headshot's fill), for an app that draws faster
 * than the camera gives poses: each pose is carried on at the head's speed for a moment past its
 * capture, and the view eased toward it, as on the other platforms. [HeadshotSession] has one of
 * its own. It needs no nets. Any thread may call it; once closed it gives no pose and takes none.
 */
class HeadshotFill : AutoCloseable {
    private var handle = HeadshotFillNative.open()

    /** A frame's centred and smoothed pose; [recentered] when it is the first from a new centre. */
    @Synchronized
    fun take(pose: HeadshotTracker.Pose, recentered: Boolean) {
        if (handle != 0L) HeadshotFillNative.take(handle, pose.values(), pose.captureNs, recentered)
    }

    /** A frame was read with no head in it. */
    @Synchronized
    fun lost() {
        if (handle != 0L) HeadshotFillNative.lost(handle)
    }

    /**
     * Writes the pose to draw at [nowNs], on the poses' capture clock, to [out]: x, y, z, yaw,
     * pitch, roll, then the same rotation as qw, qx, qy, qz. False, with [out] untouched, while no
     * head is followed.
     */
    @Synchronized
    fun at(nowNs: Long, out: DoubleArray): Boolean {
        require(out.size >= HeadshotNative.POSE_VALUES) { "headshot: a pose is ${HeadshotNative.POSE_VALUES} doubles, not ${out.size}" }
        return handle != 0L && HeadshotFillNative.at(handle, nowNs, out)
    }

    @Synchronized
    override fun close() {
        val closing = handle
        handle = 0L
        if (closing != 0L) HeadshotFillNative.close(closing)
    }
}

/** The native methods of crates/headshot-jni's fill module. Use [HeadshotFill], which owns the handle. */
internal object HeadshotFillNative {
    init {
        System.loadLibrary("headshot_jni")
    }

    @JvmStatic external fun open(): Long
    @JvmStatic external fun close(handle: Long)
    @JvmStatic external fun take(handle: Long, pose: DoubleArray, captureNs: Long, recentered: Boolean)
    @JvmStatic external fun lost(handle: Long)
    @JvmStatic external fun at(handle: Long, nowNs: Long, out: DoubleArray): Boolean
}
