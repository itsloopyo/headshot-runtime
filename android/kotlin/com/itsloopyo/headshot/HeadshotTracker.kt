// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

package com.itsloopyo.headshot

import java.io.File
import java.nio.ByteBuffer
import java.util.concurrent.locks.ReentrantReadWriteLock
import kotlin.concurrent.read
import kotlin.concurrent.write

/**
 * The Headshot tracker in an Android app: the same tracker as the browser's and the desktop's
 * (crates/headshot), run natively through crates/headshot-jni, on the app's own ONNX Runtime
 * (the onnxruntime-android package, which the app depends on).
 *
 * [frame] takes the camera's frames on one thread; [smooth] may be called on another, for an app
 * that centres the pose between the two. Close it when done: it holds the nets and a thread.
 * [close] waits for a call in progress on another thread, and every call after it throws.
 */
class HeadshotTracker private constructor(private var handle: Long) : AutoCloseable {
    private val lock = ReentrantReadWriteLock()
    /**
     * The head as the tracker gives it, or after [smooth]: crates/headshot's Pose, on
     * OpenTrack's axes, the quaternion the source of truth for the angles.
     */
    data class Pose(
        /** Centimetres. */
        val x: Double, val y: Double, val z: Double,
        /** Degrees. */
        val yaw: Double, val pitch: Double, val roll: Double,
        val qw: Double, val qx: Double, val qy: Double, val qz: Double,
        /** The frame's capture time, on the clock [frame] was given it on. */
        val captureNs: Long,
    ) {
        internal fun values() = doubleArrayOf(x, y, z, yaw, pitch, roll, qw, qx, qy, qz)

        companion object {
            internal fun of(v: DoubleArray, captureNs: Long) = Pose(v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7], v[8], v[9], captureNs)
        }
    }

    /** What a frame came to. */
    sealed interface Read {
        /** Not read: a repeat of the last frame, or ahead of the pace the phone keeps up with. */
        data object Shed : Read
        /** Read, with no head tracked on it. */
        data object NoPose : Read
        /** Read: the head, not yet anchored at the eyes, centred or smoothed by [smooth]. Under
         *  [Engine.STEADY] and [Engine.HEADLOCK] the tracker has already put it through Steady. */
        data class Tracked(val pose: Pose) : Read
    }

    private val out = DoubleArray(HeadshotNative.POSE_VALUES)

    private inline fun <T> live(call: (Long) -> T): T = lock.read {
        check(handle != 0L) { "headshot: the tracker was closed" }
        call(handle)
    }

    fun setFov(fovDeg: Double) = live { HeadshotNative.setFov(it, fovDeg) }

    /**
     * The pose net's reads a frame: "four" (the default: the narrow crop and three windows),
     * "spread" (6, the narrow crop and five windows), "all" (19, nine windows each also
     * mirrored), "two" (the narrow crop and the centre window) or "one" (the narrow crop alone).
     * Two and one are for a phone four leave short of the camera's frame rate: with no spread
     * between windows a new lock takes about 0.9 s instead of 0.27 s, and a lock on something
     * moving is dropped only by the 2 s verifier timeout. On a held-out recording with marker-measured head poses, replayed
     * through the tracker on Linux with the pose net v0.0.3 ran, the median rotation error was 3.76
     * degrees with four, 3.73 with spread and 3.41 with all. With pose-c4 int8 on three phone
     * recordings against AirPods it was 3.34 with four, 3.39 with two and 3.71 with one.
     */
    fun setPoseReads(reads: String) = live { HeadshotNative.setPoseReads(it, reads) }

    /** The frames now come turned another way at the same size (the phone turned end over end): the head is let go and found again. */
    fun restart() = live { HeadshotNative.restart(it) }

    /** The smoothing after the tracker starts again from the next pose, as when the app takes a
     *  new centre. Steady, which runs on the pose before it is centred, carries on. */
    fun restartSmoothing() = live { HeadshotNative.restartSmoothing(it) }

    /** A smoothing engine. Only Headlock runs on another (Steady); the rest run on the pose as read. */
    enum class Engine(internal val wire: String, /** The name to show the user. */ val label: String) {
        /** The pose as read. */
        OFF("off", "Off"),
        /** Accela on the pose as read, which it was tuned on. */
        ACCELA("accela", "Accela"),
        /** One-Euro on the pose as read, which it was tuned on. */
        ONE_EURO("one-euro", "One Euro"),
        /**
         * A Kalman filter on each axis that judges from the picture whether the head is moving:
         * averages a still head's noise away, follows a moving one. It has no knob.
         */
        STEADY("steady", "Steady"),
        /** Steady, then Headlock, which holds a still head still, then [Smoothing.afterHeadlockEngine]. */
        HEADLOCK("headlock", "Headlock");

        companion object {
            @Deprecated("Renamed", ReplaceWith("HEADLOCK"))
            val HOLD = HEADLOCK
        }
    }

    /** The filter run on what Headlock gives. */
    enum class AfterHeadlock(internal val wire: String) { ONE_EURO("one-euro"), ACCELA("accela") }

    /**
     * The smoothing. [knob], 0 lightest to 1 heaviest, sets Headlock, Accela and One-Euro; [moves]
     * how firmly Headlock holds an axis the head is not moving while it moves another, 0 to 1;
     * [afterHeadlock] the knob of [afterHeadlockEngine], run after Headlock, 0 for none. The defaults are the
     * tracker's own.
     */
    data class Smoothing(
        val engine: Engine = Engine.HEADLOCK,
        val knob: Double = 0.5,
        val moves: Double = 0.25,
        val afterHeadlock: Double = 0.35,
        val afterHeadlockEngine: AfterHeadlock = AfterHeadlock.ACCELA,
    ) {
        @Deprecated("Renamed", ReplaceWith("afterHeadlock"))
        val afterHold: Double get() = afterHeadlock

        @Deprecated("Renamed", ReplaceWith("afterHeadlockEngine"))
        val afterHoldEngine: AfterHeadlock get() = afterHeadlockEngine

        @Deprecated("afterHold is now afterHeadlock")
        fun copy(
            engine: Engine = this.engine,
            knob: Double = this.knob,
            moves: Double = this.moves,
            afterHoldEngine: AfterHeadlock = this.afterHeadlockEngine,
            afterHold: Double,
        ) = Smoothing(engine, knob, moves, afterHold, afterHoldEngine)
    }

    fun setSmoothing(s: Smoothing) =
        live { HeadshotNative.setSmoothing(it, s.engine.wire, s.afterHeadlockEngine.wire, s.knob, s.moves, s.afterHeadlock) }

    /**
     * Accela's and One-Euro's parameters one by one, in place of those [setSmoothing]'s knob
     * set (Headlock and the filter after it keep the knob's), and how far One-Euro's output is led.
     * A later [setSmoothing] puts the knob's parameters back. Every value is to be finite and 0 or
     * more, and One-Euro's min cutoff and beta are not both 0 on either axis set (a filter that
     * never moves).
     */
    fun setFilterParams(
        accelaRotationDeadzone: Double, accelaPositionDeadzone: Double,
        accelaRotationSmoothing: Double, accelaPositionSmoothing: Double,
        oneEuroPosMinCutoff: Double, oneEuroPosBeta: Double,
        oneEuroRotMinCutoff: Double, oneEuroRotBeta: Double,
        oneEuroLeadMs: Double,
    ) = live {
        HeadshotNative.setFilterParams(
            it,
            doubleArrayOf(
                accelaRotationDeadzone, accelaPositionDeadzone, accelaRotationSmoothing, accelaPositionSmoothing,
                oneEuroPosMinCutoff, oneEuroPosBeta, oneEuroRotMinCutoff, oneEuroRotBeta,
            ),
            oneEuroLeadMs,
        )
    }

    /**
     * One camera frame: its luma plane in a direct [ByteBuffer], upright and not mirrored,
     * [width] bytes a row with no padding, captured at [captureNs] on CLOCK_BOOTTIME
     * (SystemClock.elapsedRealtimeNanos). A camera whose SENSOR_INFO_TIMESTAMP_SOURCE is REALTIME
     * stamps its frames on that clock. Not to be called on two threads at once. The luma is read
     * from the buffer's start, whatever its position. Throws [IllegalStateException] for a width
     * or height not over 0, or a buffer of fewer than [width] times [height] bytes.
     */
    fun frame(luma: ByteBuffer, width: Int, height: Int, captureNs: Long): Read {
        require(luma.isDirect) { "headshot: the luma is to be a direct ByteBuffer" }
        return when (val read = live { HeadshotNative.frame(it, luma, width, height, captureNs, out) }) {
            HeadshotNative.FRAME_SHED -> Read.Shed
            HeadshotNative.FRAME_NO_POSE -> Read.NoPose
            HeadshotNative.FRAME_POSE -> Read.Tracked(Pose.of(out, captureNs))
            else -> error("headshot: frame returned $read")
        }
    }

    /**
     * Smooths a pose [frame] gave, after the app has centred it. Null for one the smoothing no
     * longer holds: from before a [restart] (a frame read while the restart was made can give
     * one), or more than eight poses back. Throws [IllegalStateException] for a pose with a
     * number that is not finite.
     */
    fun smooth(centred: Pose): Pose? {
        val values = centred.values()
        return if (live { HeadshotNative.smooth(it, values, centred.captureNs) }) Pose.of(values, centred.captureNs) else null
    }

    /**
     * The tracker's status as JSON: tracking, frame size, the crop and localizer boxes, rates and
     * timings. It waits for a frame being read, as do [setFov], [setPoseReads] and [restart].
     */
    fun status(): String = live { HeadshotNative.status(it) }

    override fun close() = lock.write {
        val closing = handle
        // Zeroed first: the native side has taken the handle even when its close throws.
        handle = 0L
        if (closing != 0L) HeadshotNative.close(closing)
    }

    companion object {
        /** The camera's diagonal field of view the runtime takes, in degrees, until the app knows the camera's own. */
        const val DEFAULT_FOV_DEG = 72.0

        /** The models the tracker reads, which the app ships and hands over as files, with their licence (headshot/LICENSE) beside them. */
        val MODELS = listOf("headshot/head-localizer.onnx", "headshot/head-landmarks.onnx", "headshot/pose-c5-int8conv.onnx")

        /**
         * Loads the nets from [models] (a folder holding [MODELS]) and reads each once, so the
         * first frame does not wait on what a first read sets up. [fovDeg] is the camera's
         * diagonal field of view, over 0 and under 180 degrees. ONNX Runtime is the app's onnxruntime-android, 1.22 or later.
         */
        fun open(models: File, fovDeg: Double): HeadshotTracker {
            for (name in MODELS) check(File(models, name).isFile) { "headshot: ${File(models, name)} is missing" }
            return HeadshotTracker(HeadshotNative.open("libonnxruntime.so", models.path, fovDeg))
        }
    }
}
