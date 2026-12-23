// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

package com.itsloopyo.headshot

import kotlin.math.abs
import kotlin.math.atan2
import kotlin.math.roundToInt

/**
 * Which way up a device on a stand is, as the display rotation that would stand its screen
 * upright. The display's own can be wrong there: it stays as it was while the device lies nearly
 * flat, or with rotation locked. A turn counts once the device has gone [MARGIN_DEG] past the edge
 * of its quarter and stayed past it for [DWELL_NS]: each turn lets the head go and recenters, and
 * a knock to a leaning device swings its angle through a whole quarter. For one thread.
 */
internal class HeadshotStanding(displayDeg: Int) {
    /** 0, 90, 180 or 270. */
    var displayDeg = displayDeg
        private set

    private var turningTo: Int? = null
    private var turningSinceNs = 0L

    /** The device's clockwise [angle] from its natural orientation at [nowNs], or null when it lies too flat to have one. */
    fun take(angle: Int?, nowNs: Long): Int {
        // (Flat neither turns the device nor ends a turn begun.)
        val to = if (angle == null) turningTo ?: return displayDeg else {
            val off = abs(((angle + displayDeg) % 360 + 540) % 360 - 180)
            if (off <= 45 + MARGIN_DEG) {
                turningTo = null
                return displayDeg
            }
            (360 - (angle + 45) / 90 * 90 % 360) % 360
        }
        if (to != turningTo) {
            turningTo = to
            turningSinceNs = nowNs
        }
        if (nowNs - turningSinceNs >= DWELL_NS) {
            turningTo = null
            displayDeg = to
        }
        return displayDeg
    }

    companion object {
        const val MARGIN_DEG = 10
        const val DWELL_NS = 1_500_000_000L

        /** Which way is up in the device's axes, by its rotation vector (w, x, y, z). */
        fun up(q: FloatArray): FloatArray {
            val (w, x, y, z) = q
            return floatArrayOf(2 * (x * z - w * y), 2 * (y * z + w * x), 1 - 2 * (x * x + y * y))
        }

        /** The device's clockwise angle from its natural orientation, 0 to 359, by which way is [up] (any length); null when it lies within about 27 degrees of flat. */
        fun angle(up: FloatArray): Int? {
            val (x, y, z) = up
            if ((x * x + y * y) * 4 < z * z || (x == 0f && y == 0f)) return null
            return ((90 - Math.toDegrees(atan2(y, -x).toDouble()).roundToInt()) % 360 + 360) % 360
        }
    }
}
