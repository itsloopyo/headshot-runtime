// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

package com.itsloopyo.headshot

import java.util.concurrent.locks.ReentrantReadWriteLock
import kotlin.concurrent.read
import kotlin.concurrent.write

/**
 * The centre for a phone stood before the player (crates/headshot's phone module): the
 * tracker's pose is carried into a world whose vertical is gravity's by the phone's rotation
 * sensor, and centred there by Guided, as iOS's ARKit poses are. A turn about the vertical reads
 * as yaw however the phone or the head was tipped at the centre, the phone turned or tipped
 * after the centre does not move the pose, leans are read level, and tipping the phone asks for
 * a recenter.
 *
 * A recenter is asked for ([request]) and waited on: while one is [pending] the app shows a
 * prompt to hold still, and the centre is taken once the head has held still for a second after
 * a second's grace, or ten seconds after it was asked for. [sessionReset] starts a session: its first tracked frame is
 * taken at once without a word, and a recenter is asked for 1.5 s later.
 *
 * It needs no nets. Close it when done; every call after
 * [close] throws.
 */
class HeadshotCentre : AutoCloseable {
    /** Why a recenter was asked for. The numbers are the native side's; never renumber. */
    enum class Reason(internal val wire: Int) {
        MANUAL(0), TRACKING_START(1), APP_FOREGROUND(2), ROTATION(3), DEVICE_MOVED(4), FACE_REACQUIRED(5), HEADPHONES_CHANGED(6);

        internal companion object {
            fun of(wire: Int): Reason = entries.single { it.wire == wire }
        }
    }

    /** Whether [step] took a centre. Each one is a reason to start the smoothing again. */
    sealed interface Taken {
        data object No : Taken
        /** A session's first frame: the player is not told. */
        data object Silently : Taken
        /** The recenter that was pending: the player and the game are told. */
        data class For(val reason: Reason) : Taken
    }

    data class Step(val taken: Taken, val pose: HeadshotTracker.Pose)

    private val lock = ReentrantReadWriteLock()
    private var handle = HeadshotCentreNative.open()

    private inline fun <T> live(call: (Long) -> T): T = lock.read {
        check(handle != 0L) { "headshot: the centre was closed" }
        call(handle)
    }

    /**
     * The rotation sensor's latest reading: Android's rotation vector as
     * SensorManager.getQuaternionFromVector gives it (w, x, y, z), the turn the camera's frames
     * are given to stand upright on the display (0, 90, 180 or 270 degrees; [step] with a
     * rotation of its own carries its frame by that instead), and whether its
     * heading is gyro-fused (false for TYPE_GEOMAGNETIC_ROTATION_VECTOR, which is too noisy for
     * every frame: its reading, heading left out, places the camera only while a centre is
     * waited on, and tipping the phone asks for a recenter). Throws
     * [IllegalArgumentException] for a quaternion that is not a unit one or another rotation.
     * With no reading ever given, the camera is taken as upright.
     */
    fun setSensor(qw: Double, qx: Double, qy: Double, qz: Double, displayRotationDeg: Int, headingTrusted: Boolean) =
        live { HeadshotCentreNative.setSensor(it, qw, qx, qy, qz, displayRotationDeg, headingTrusted) }

    /**
     * One tracked frame, timed by its capture time: [raw] as [HeadshotTracker.frame] gives it
     * (not anchored at the eyes). Returns whether a centre was taken on it and the pose relative
     * to the centre, anchored between the eyes, for [HeadshotTracker.smooth] or the app's own
     * smoothing. The frame is carried by the display rotation [setSensor] was last given.
     * Throws [IllegalStateException] for a pose with a number that is not finite.
     */
    fun step(raw: HeadshotTracker.Pose): Step {
        val values = raw.values()
        val wire = live { HeadshotCentreNative.step(it, values, raw.captureNs) }
        return Step(taken(wire), HeadshotTracker.Pose.of(values, raw.captureNs))
    }

    /**
     * As [step], for a frame turned upright by [displayRotationDeg] (0, 90, 180 or 270): the
     * display rotation it was captured at, which then carries it in place of [setSensor]'s.
     * Throws [IllegalArgumentException] for another rotation, and [IllegalStateException] for a
     * pose with a number that is not finite.
     */
    fun step(raw: HeadshotTracker.Pose, displayRotationDeg: Int): Step {
        val values = raw.values()
        val wire = live { HeadshotCentreNative.stepAt(it, values, raw.captureNs, displayRotationDeg) }
        return Step(taken(wire), HeadshotTracker.Pose.of(values, raw.captureNs))
    }

    private fun taken(wire: Int): Taken = when (wire) {
        HeadshotCentreNative.TAKEN_NO -> Taken.No
        HeadshotCentreNative.TAKEN_SILENTLY -> Taken.Silently
        else -> Taken.For(Reason.of(wire - HeadshotCentreNative.TAKEN_FOR))
    }

    /**
     * Asks for a recenter, in place of any pending. It is timed from the next tracked frame, on
     * the frames' own clock.
     */
    fun request(reason: Reason) = live { HeadshotCentreNative.request(it, reason.wire) }

    /** The recenter waiting on a still head, or null. */
    fun pending(): Reason? = live { HeadshotCentreNative.pending(it) }.let { if (it < 0) null else Reason.of(it) }

    /**
     * How near the [pending] recenter is to being taken, for the prompt to show: 0 while the head
     * moves, up towards 1 while it holds still, and 1 once there is a centre and none is pending.
     */
    fun lockOn(): Double = live { HeadshotCentreNative.lockOn(it) }

    /** Tracking started: the next tracked frame is the centre, and the session's recenter follows. A recenter pending stays. */
    fun sessionReset() = live { HeadshotCentreNative.sessionReset(it) }

    /** Tracking stopped: no centre, nothing pending, no sensor reading. */
    fun clear() = live { HeadshotCentreNative.clear(it) }

    /** Whether a session asks for its own recenter 1.5 s in (on unless set off, as for screenshots). */
    fun setSessionStartRecenter(on: Boolean) = live { HeadshotCentreNative.setSessionStartRecenter(it, on) }

    override fun close() = lock.write {
        val closing = handle
        handle = 0L
        if (closing != 0L) HeadshotCentreNative.close(closing)
    }
}

/** The native methods of crates/headshot-jni's centre module. Use [HeadshotCentre], which owns the handle. */
internal object HeadshotCentreNative {
    init {
        System.loadLibrary("headshot_jni")
    }

    const val TAKEN_NO = 0
    const val TAKEN_SILENTLY = 1
    const val TAKEN_FOR = 2

    @JvmStatic external fun open(): Long
    @JvmStatic external fun close(handle: Long)
    /** Throws [IllegalArgumentException] for a quaternion that is not a unit one, or a rotation not 0, 90, 180 or 270. */
    @JvmStatic external fun setSensor(handle: Long, w: Double, x: Double, y: Double, z: Double, displayRotationDeg: Int, heading: Boolean)
    /** [pose] in, the raw pose; out, the centred one. Returns TAKEN_NO, TAKEN_SILENTLY or TAKEN_FOR plus the reason's number. */
    @JvmStatic external fun step(handle: Long, pose: DoubleArray, captureNs: Long): Int
    /** As [step], for a frame at [displayRotationDeg]. Throws [IllegalArgumentException] for a rotation not 0, 90, 180 or 270. */
    @JvmStatic external fun stepAt(handle: Long, pose: DoubleArray, captureNs: Long, displayRotationDeg: Int): Int
    /** Throws [IllegalArgumentException] for a number no reason has. */
    @JvmStatic external fun request(handle: Long, reason: Int)
    /** The pending reason's number, or -1. */
    @JvmStatic external fun pending(handle: Long): Int
    /** From 0 to 1. */
    @JvmStatic external fun lockOn(handle: Long): Double
    @JvmStatic external fun sessionReset(handle: Long)
    @JvmStatic external fun clear(handle: Long)
    @JvmStatic external fun setSessionStartRecenter(handle: Long, on: Boolean)
}
