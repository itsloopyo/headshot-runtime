// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

package com.itsloopyo.headshot

import java.util.concurrent.locks.ReentrantReadWriteLock
import kotlin.concurrent.read
import kotlin.concurrent.write

/**
 * Accela and One-Euro (crates/headshot's smoothing) on poses from another tracker, such as
 * MediaPipe's, which has no view of the face for Steady and Headlock. [DEFAULT_ENGINE] at
 * [DEFAULT_KNOB] until set otherwise. It needs no nets. Close it when done;
 * every call after [close] throws.
 */
class HeadshotSmoother : AutoCloseable {
    private val lock = ReentrantReadWriteLock()
    private var handle = HeadshotSmootherNative.open()

    private inline fun <T> live(call: (Long) -> T): T = lock.read {
        check(handle != 0L) { "headshot: the smoother was closed" }
        call(handle)
    }

    /**
     * [HeadshotTracker.Engine.OFF], [HeadshotTracker.Engine.ACCELA] or
     * [HeadshotTracker.Engine.ONE_EURO]; another engine starts from the next pose. Throws
     * [IllegalArgumentException] for Steady or Headlock.
     */
    fun setEngine(engine: HeadshotTracker.Engine) = live { HeadshotSmootherNative.setEngine(it, engine.wire) }

    /**
     * Each filter's parameters, as [HeadshotTracker.setFilterParams] takes them. The filters keep
     * their state, so a slider dragged does not make the pose jump.
     */
    fun setParams(
        accelaRotationDeadzone: Double, accelaPositionDeadzone: Double,
        accelaRotationSmoothing: Double, accelaPositionSmoothing: Double,
        oneEuroPosMinCutoff: Double, oneEuroPosBeta: Double,
        oneEuroRotMinCutoff: Double, oneEuroRotBeta: Double,
        oneEuroLeadMs: Double,
    ) = live {
        HeadshotSmootherNative.setParams(
            it,
            doubleArrayOf(
                accelaRotationDeadzone, accelaPositionDeadzone, accelaRotationSmoothing, accelaPositionSmoothing,
                oneEuroPosMinCutoff, oneEuroPosBeta, oneEuroRotMinCutoff, oneEuroRotBeta,
            ),
            oneEuroLeadMs,
        )
    }

    /** As the other [setParams], with [p] as [paramsFor] gives them or as the user changed them. */
    fun setParams(p: Params) = setParams(
        p.accelaRotationDeadzone, p.accelaPositionDeadzone, p.accelaRotationSmoothing, p.accelaPositionSmoothing,
        p.oneEuroPosMinCutoff, p.oneEuroPosBeta, p.oneEuroRotMinCutoff, p.oneEuroRotBeta, p.oneEuroLeadMs,
    )

    /** Each filter's parameters, as [setParams] takes them. */
    data class Params(
        val accelaRotationDeadzone: Double,
        val accelaPositionDeadzone: Double,
        val accelaRotationSmoothing: Double,
        val accelaPositionSmoothing: Double,
        val oneEuroPosMinCutoff: Double,
        val oneEuroPosBeta: Double,
        val oneEuroRotMinCutoff: Double,
        val oneEuroRotBeta: Double,
        val oneEuroLeadMs: Double,
    )

    companion object {
        /** The engine a new smoother runs. */
        val DEFAULT_ENGINE = HeadshotTracker.Engine.ONE_EURO

        /** The knob a new smoother's parameters are set from ([paramsFor]). */
        const val DEFAULT_KNOB = 0.75

        /**
         * The runtime's parameters for [knob], 0 lightest to 1 heaviest: what a new smoother runs
         * at [DEFAULT_KNOB]. Throws [IllegalArgumentException] for a knob that is not finite.
         */
        fun paramsFor(knob: Double): Params {
            val v = DoubleArray(9)
            HeadshotSmootherNative.paramsFor(knob, v)
            return Params(v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7], v[8])
        }
    }

    /** The filters start again from the next pose, as at a centre taken. */
    fun reset() = live { HeadshotSmootherNative.reset(it) }

    /**
     * One pose, centred, smoothed on its capture time. Throws [IllegalStateException] for a pose
     * with a number that is not finite.
     */
    fun filter(pose: HeadshotTracker.Pose): HeadshotTracker.Pose {
        val values = pose.values()
        live { HeadshotSmootherNative.filter(it, values, pose.captureNs) }
        return HeadshotTracker.Pose.of(values, pose.captureNs)
    }

    override fun close() = lock.write {
        val closing = handle
        handle = 0L
        if (closing != 0L) HeadshotSmootherNative.close(closing)
    }
}

/** The native methods of crates/headshot-jni's smoother module. Use [HeadshotSmoother], which owns the handle. */
internal object HeadshotSmootherNative {
    init {
        System.loadLibrary("headshot_jni")
    }

    @JvmStatic external fun open(): Long
    @JvmStatic external fun close(handle: Long)
    /** Throws [IllegalArgumentException] for a name other than off, accela or one-euro. */
    @JvmStatic external fun setEngine(handle: Long, engine: String)
    /** [params] in crates/headshot-jni's FILTER_PARAMS order. Throws [IllegalArgumentException] for one below 0 or not finite. */
    @JvmStatic external fun setParams(handle: Long, params: DoubleArray, leadMs: Double)
    /** Writes [knob]'s parameters, in FILTER_PARAMS order, then One Euro's lead, to [out]. */
    @JvmStatic external fun paramsFor(knob: Double, out: DoubleArray)
    @JvmStatic external fun reset(handle: Long)
    /** [pose] in, the centred pose; out, the smoothed one. */
    @JvmStatic external fun filter(handle: Long, pose: DoubleArray, captureNs: Long)
}
