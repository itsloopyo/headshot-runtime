// SPDX-License-Identifier: MIT
// Copyright (c) 2026 itsloopyo

package com.itsloopyo.headshot

import java.nio.ByteBuffer
import kotlin.math.roundToInt

/**
 * The shutter and gain of a camera whose own exposure is off. The shutter stays at [LONGEST_NS]
 * and the gain follows the room: the tracker reads a noisy picture better than a smeared one, and
 * a camera left to itself in a dim room took 42 to 83 ms a picture, down to 14 pictures a second.
 * Only a place too bright at the lowest gain shortens the shutter, down to the sensor's
 * [shortestNs]. It begins at [iso] and [exposureNs]. For one thread.
 */
internal class HeadshotExposure(
    private val minIso: Int, private val maxIso: Int, private val shortestNs: Long,
    iso: Int = FIRST_ISO, exposureNs: Long = LONGEST_NS,
) {
    var iso = iso.coerceIn(minIso, maxIso)
        private set
    var exposureNs = exposureNs.coerceIn(shortestNs, LONGEST_NS)
        private set

    private var mean = Double.NaN

    /** A picture's [brightness]. True when [iso] or [exposureNs] changed. */
    fun take(brightness: Double): Boolean {
        mean = if (mean.isNaN()) brightness else 0.5 * mean + 0.5 * brightness
        if (mean in DARK..BRIGHT) return false
        // (A step at a time: one flash does not slam the gain. A picture all white or black says only
        // that the light is far off, so it takes a longer step.)
        val by = TARGET / mean.coerceAtLeast(1.0)
        val step = when {
            mean > WHITE -> 1 / FAR_STEP
            mean < BLACK -> by.coerceAtMost(FAR_STEP)
            else -> by.coerceIn(1 / STEP, STEP)
        }
        val light = iso.toDouble() * exposureNs * step
        val wanted = (light / LONGEST_NS).roundToInt()
        val newIso = wanted.coerceIn(minIso, maxIso)
        val newNs = if (wanted < minIso) (light / minIso).toLong().coerceIn(shortestNs, LONGEST_NS) else LONGEST_NS
        if (newIso == iso && newNs == exposureNs) return false
        iso = newIso
        exposureNs = newNs
        // (The change takes a few pictures to show, so it is judged on new ones alone.)
        mean = Double.NaN
        return true
    }

    companion object {
        const val FIRST_ISO = 2400
        const val LONGEST_NS = 12_000_000L
        private const val TARGET = 100.0
        private const val DARK = 70.0
        private const val BRIGHT = 135.0
        private const val STEP = 1.5
        private const val BLACK = 20.0
        private const val WHITE = 220.0
        private const val FAR_STEP = 4.0

        /** The mean of the luma in the middle half of a picture, where the face is: a lamp or window at its edge is left out. */
        fun brightness(luma: ByteBuffer, stride: Int, width: Int, height: Int): Double {
            var sum = 0
            for (y in 0 until 16) {
                val row = (height / 4 + height / 2 * y / 16) * stride
                for (x in 0 until 16) sum += luma.get(row + width / 4 + width / 2 * x / 16).toInt() and 0xFF
            }
            return sum / 256.0
        }
    }
}
