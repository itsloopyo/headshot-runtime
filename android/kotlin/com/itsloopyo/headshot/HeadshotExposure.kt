// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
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
 *
 * Some phones are reported to give a nearly black picture in a lit room with their own exposure
 * off. What a camera lists does not tell: a Galaxy A54's lists neither the manual sensor nor the
 * shutter and gain among what a request may set, and its gain follows them. So a picture still
 * black at the most light is tried with the camera's own exposure ([own]). Where that is bright
 * and the most light black again, [TRIALS] times running, the camera keeps its own. Otherwise, as
 * with a covered lens, the shutter and gain come back.
 */
internal class HeadshotExposure(
    private val minIso: Int, private val maxIso: Int, private val shortestNs: Long,
    iso: Int = FIRST_ISO, exposureNs: Long = LONGEST_NS,
) {
    var iso = iso.coerceIn(minIso, maxIso)
        private set
    var exposureNs = exposureNs.coerceIn(shortestNs, LONGEST_NS)
        private set

    /** The camera is to expose by itself, with [iso] and [exposureNs] unused. */
    var own = false
        private set

    private var kept = false
    private var mean = Double.NaN
    /** The brightnesses running that were black at the most light. */
    private var blacks = 0
    /** The trials running in which the camera's own picture was bright. */
    private var bright = 0
    private var trialLeft = 0
    private var untilTrial = 0
    private var nextRest = FIRST_REST

    /** A picture's [brightness]. True when [iso], [exposureNs] or [own] changed. */
    fun take(brightness: Double): Boolean {
        if (kept) return false
        if (own) return tried(brightness)
        mean = if (mean.isNaN()) brightness else 0.5 * mean + 0.5 * brightness
        if (mean < BLACK && iso == maxIso && exposureNs == LONGEST_NS) return black(brightness)
        blacks = 0
        if (mean >= BLACK && bright > 0) rest()
        if (mean >= DARK) {
            untilTrial = 0
            nextRest = FIRST_REST
        }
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

    /** A picture black at the most light. */
    private fun black(brightness: Double): Boolean {
        if (untilTrial > 0) {
            untilTrial--
            return false
        }
        // (A hand over the lens for a moment is not a camera that gives black pictures.)
        blacks = if (brightness < BLACK) blacks + 1 else 0
        if (blacks < BLACKS) return false
        blacks = 0
        kept = bright == TRIALS
        own = true
        trialLeft = TRIAL
        return true
    }

    /** A picture's brightness at the camera's own exposure. */
    private fun tried(brightness: Double): Boolean {
        if (brightness >= DARK) {
            bright++
        } else {
            if (--trialLeft > 0) return false
            rest()
        }
        own = false
        mean = Double.NaN
        return true
    }

    /** After a trial that did not show the camera's own exposure to be needed: each is longer in coming again, as in a dark room it slows the pictures. */
    private fun rest() {
        bright = 0
        untilTrial = nextRest
        nextRest = (nextRest * 2).coerceAtMost(LONGEST_REST)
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
        private const val BLACKS = 2
        private const val TRIALS = 2
        /** How many brightnesses the camera's own exposure has to settle in. */
        private const val TRIAL = 4
        /** How many brightnesses black at the most light pass before the next trial. */
        private const val FIRST_REST = 10
        private const val LONGEST_REST = 320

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
