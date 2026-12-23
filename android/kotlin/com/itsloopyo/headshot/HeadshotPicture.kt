// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

package com.itsloopyo.headshot

import java.nio.ByteBuffer
import kotlin.math.atan
import kotlin.math.hypot
import kotlin.math.min

/** What a camera's pictures need before [HeadshotTracker.frame] can read them. Nothing here is Android's. */
object HeadshotPicture {
    /**
     * The turn, in degrees clockwise, that stands a front camera's picture upright on the display:
     * [sensorDeg] is the camera's SENSOR_ORIENTATION, [displayDeg] the display's rotation.
     */
    fun frontTurn(sensorDeg: Int, displayDeg: Int): Int = (sensorDeg + displayDeg) % 360

    /**
     * The diagonal field of view, in degrees, of a [width] by [height] picture from a lens of
     * [focalMm]. The sensor is [sensorWidthMm] by [sensorHeightMm] over all its pixels
     * ([pixelsWide] by [pixelsHigh]), and the picture is the largest of its shape in the active ones.
     */
    fun diagonalFov(
        focalMm: Double, sensorWidthMm: Double, sensorHeightMm: Double,
        pixelsWide: Int, pixelsHigh: Int, activeWide: Int, activeHigh: Int, width: Int, height: Int,
    ): Double {
        val scale = min(activeWide.toDouble() / width, activeHigh.toDouble() / height)
        val wide = width * scale * sensorWidthMm / pixelsWide
        val high = height * scale * sensorHeightMm / pixelsHigh
        return Math.toDegrees(2 * atan(hypot(wide, high) / (2 * focalMm)))
    }

    /** Turns pictures of one size upright, keeping its arrays from one to the next. For one thread. */
    class Upright(private val width: Int, private val height: Int) {
        private val row = ByteArray(width)
        private val turned = ByteArray(width * height)

        /** The last picture turned, rows with no padding: direct, as [HeadshotTracker.frame] takes it. */
        val luma: ByteBuffer = ByteBuffer.allocateDirect(width * height)

        /**
         * Puts the luma plane [from], whose rows are [stride] bytes apart, into [luma] turned
         * [turn] degrees clockwise (0, 90, 180 or 270). At 90 and 270 [luma] is height by width.
         */
        fun turn(from: ByteBuffer, stride: Int, turn: Int) {
            val plane = from.duplicate()
            for (y in 0 until height) {
                plane.position(y * stride)
                plane.get(row, 0, width)
                // (Where the row's first pixel goes, and how far apart its pixels then are.)
                val start: Int
                val step: Int
                when (turn) {
                    0 -> { start = y * width; step = 1 }
                    90 -> { start = height - 1 - y; step = height }
                    180 -> { start = (height - y) * width - 1; step = -1 }
                    270 -> { start = (width - 1) * height + y; step = -height }
                    else -> throw IllegalArgumentException("headshot: a picture turned $turn degrees")
                }
                var at = start
                for (x in 0 until width) {
                    turned[at] = row[x]
                    at += step
                }
            }
            luma.clear()
            luma.put(turned)
        }
    }
}
