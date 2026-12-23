// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

package com.itsloopyo.headshot

import android.system.Os
import java.nio.ByteBuffer

/**
 * The native methods of crates/headshot-jni. Use [HeadshotTracker], which owns the handle.
 * A method throws with the tracker's own message when it fails: [IllegalArgumentException] for
 * a setting the tracker refuses, [IllegalStateException] for any other failure (a frame it
 * refuses among them) or a panic.
 */
internal object HeadshotNative {
    init {
        // Microsoft's builds of ONNX Runtime from 1.29 send telemetry unless this is set before they load.
        Os.setenv("ORT_DISABLE_TELEMETRY", "1", true)
        // ONNX Runtime first: libheadshot_jni opens it by name, and finds the app's own copy.
        System.loadLibrary("onnxruntime")
        System.loadLibrary("headshot_jni")
    }

    const val FRAME_SHED = 0
    const val FRAME_NO_POSE = 1
    const val FRAME_POSE = 2
    const val POSE_VALUES = 10

    /** Throws [IllegalArgumentException] for a field of view that is not over 0 and under 180, or nets that will not load. */
    @JvmStatic external fun open(onnxruntime: String, models: String, fovDeg: Double): Long
    @JvmStatic external fun close(handle: Long)
    /** Throws [IllegalArgumentException] for a field of view that is not over 0 and under 180. */
    @JvmStatic external fun setFov(handle: Long, fovDeg: Double)
    /** Throws [IllegalArgumentException] for a name it does not know. */
    @JvmStatic external fun setPoseReads(handle: Long, reads: String)
    @JvmStatic external fun restart(handle: Long)
    @JvmStatic external fun restartSmoothing(handle: Long)
    /** Throws [IllegalArgumentException] for a name it does not know, or a knob, moves or afterHeadlock below 0 or not finite. */
    @JvmStatic external fun setSmoothing(handle: Long, engine: String, afterHeadlockEngine: String, knob: Double, moves: Double, afterHeadlock: Double)
    /** [params] in crates/headshot-jni's FILTER_PARAMS order. Throws [IllegalArgumentException] for one below 0 or not finite. */
    @JvmStatic external fun setFilterParams(handle: Long, params: DoubleArray, leadMs: Double)
    @JvmStatic external fun frame(handle: Long, luma: ByteBuffer, width: Int, height: Int, captureNs: Long, out: DoubleArray): Int
    /** False, with [pose] untouched, for a pose the smoothing no longer holds. */
    @JvmStatic external fun smooth(handle: Long, pose: DoubleArray, captureNs: Long): Boolean
    @JvmStatic external fun status(handle: Long): String
}
