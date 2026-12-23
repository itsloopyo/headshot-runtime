// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

package com.itsloopyo.headshot

/**
 * Response curves (crates/headshot's response): how far one axis of the pose goes for how far
 * the head went, and the rules an app's editor changes a curve by.
 *
 * A [Curve] is a monotone cubic through (0, 0) and up to [MAX_POINTS] points each way, with
 * slope 1 at the centre, so small moves are as they were with no curve. No gain is applied: the
 * app sends `curve.respond(value) * gain` with its own gain for the axis. A point's y is stored
 * at a gain of 1, and what the user sees and the graph's top are in output units
 * (shown = gain * y), so each rule that takes a shown value takes the gain too, and throws
 * [IllegalArgumentException] for one that is not finite and above 0.
 *
 * A [Preset] is the curves of all six axes at once ([Axis]), the same in every app.
 *
 * Only [sideFault] checks points. Every rule takes a valid curve and gives one. It needs no nets.
 */
object HeadshotResponse {
    /** The most points a side holds. */
    const val MAX_POINTS = 5

    /** Whether an axis turns (yaw, pitch, roll: degrees) or moves (x, y, z: centimetres). */
    enum class Kind(internal val wire: Int) {
        ROTATION(0),
        POSITION(1);

        /** What an editor holds this kind of axis to. */
        val limits: Limits by lazy {
            val v = DoubleArray(HeadshotResponseNative.LIMITS_VALUES)
            HeadshotResponseNative.limits(wire, v)
            Limits(v[0], v[1], v[2], v[3], v[4], v[5], v[6])
        }
    }

    /** A direction of an axis: [NEG] is the side of its negative values as the app sends them. */
    enum class Side(internal val wire: Int) {
        NEG(0),
        POS(1),
    }

    /** The six axes of a pose, in the order a set of six curves is given in. */
    enum class Axis(internal val wire: Int, val kind: Kind) {
        YAW(0, Kind.ROTATION),
        PITCH(1, Kind.ROTATION),
        ROLL(2, Kind.ROTATION),
        X(3, Kind.POSITION),
        Y(4, Kind.POSITION),
        Z(5, Kind.POSITION),
    }

    /**
     * The curves of all six axes at once, in the order an app lists them. A preset sets no
     * gain. [id] never changes: it is for an app's storage and its localisation keys. The
     * numbers are what people report using.
     */
    enum class Preset(internal val wire: Int, val id: String) {
        /** Every axis the identity: the default, and what a reset gives. */
        EVEN(0, "even"),

        /**
         * Yaw one point (28, 100) and pitch one point (22, 60), both linked; roll, x, y and z
         * even. From Fly Away Simulation's head-tracking guide for MSFS 2024: "Aim for about
         * 90-110 degrees of virtual yaw from 25-30 degrees of real movement", pitch "20-25
         * degrees real gives roughly 55-70 degrees virtual", and translation close to 1:1.
         * https://flyawaysimulation.com/ask/answers/best-head-tracking-settings-msfs-2024/
         */
        COCKPIT(1, "cockpit"),

        /**
         * Yaw one point (30, 180), linked; pitch [COCKPIT]'s; roll, x, y and z even. 180
         * degrees in game from a modest turn of the head is the common setup for combat flight
         * sims. opentrack's Quick Start wiki: "at 15 degrees movement in game will be 180 deg
         * for the yaw setting". An IL-2 forum profile has yaw 24 at 180
         * (https://forum.il2sturmovik.com/topic/31162-mapping-in-trackhat/). 30 is on the
         * gentle side of those.
         */
        LOOK_BEHIND(2, "look-behind");

        /** The preset's curve for one axis. */
        fun curve(axis: Axis): Curve {
            val v = DoubleArray(HeadshotResponseNative.CURVE_VALUES)
            HeadshotResponseNative.presetCurve(wire, axis.wire, v)
            return Curve.of(v)
        }

        /** The preset's six curves, in [Axis]'s order. */
        fun curves(): List<Curve> = Axis.values().map { curve(it) }

        companion object {
            /** The preset with this [id], or null. */
            fun fromId(id: String): Preset? = values().firstOrNull { it.id == id }

            /**
             * The preset these six curves are, given in [Axis]'s order, or null for any other
             * set. Curves are compared by the points each direction uses, exactly: a
             * [Curve.neg] kept while linked does not count, and a curve that is not linked with
             * both sides the same is the linked curve with those points. Throws
             * [IllegalArgumentException] for a list that is not six curves.
             */
            fun matching(curves: List<Curve>): Preset? {
                require(curves.size == Axis.values().size) { "headshot: a preset is matched to ${Axis.values().size} curves, not ${curves.size}" }
                val v = DoubleArray(curves.size * HeadshotResponseNative.CURVE_VALUES)
                curves.forEachIndexed { i, curve -> curve.wire.copyInto(v, i * HeadshotResponseNative.CURVE_VALUES) }
                val found = HeadshotResponseNative.presetMatching(v)
                return if (found < 0) null else values()[found]
            }
        }
    }

    /** [x] is how far the head is from the centre, and [y] what that becomes at a gain of 1. */
    data class Point(val x: Double, val y: Double)

    data class Limits(
        /** The graph shows this much input each way, and no point's x is moved past it. */
        val input: Double,
        /** The graph's top, in output units: the outermost point is not dragged above it. */
        val output: Double,
        /** A moved point stays this far from its neighbours in x. */
        val spacing: Double,
        /** A side's only point is not moved closer to the centre than this. */
        val singlePointMin: Double,
        /** Where an even side's handle is shown, on the straight line. */
        val defaultHandle: Double,
        /** Each side reaches this before a measurement is used. */
        val measureMin: Double,
        /** The lowest y a side's first point is moved to. */
        val minOutput: Double,
    )

    /** What is wrong with a stored side ([sideFault]). */
    enum class Fault {
        TOO_MANY_POINTS,
        NOT_FINITE,
        X_NOT_INCREASING,
        Y_NOT_POSITIVE,
        Y_DECREASING,
    }

    /** A curve with a point added or removed, and the index of the point the editor selects. */
    data class Edit(val curve: Curve, val selected: Int)

    /**
     * A side read from storage, checked: null for one a [Curve] may hold, else its first fault.
     * Too many points, a number that is not finite, an x not above the one before it (0 before
     * the first), a y not above 0, a y below the one before it.
     */
    fun sideFault(points: List<Point>): Fault? {
        val pairs = DoubleArray(2 * points.size)
        points.forEachIndexed { i, p ->
            pairs[2 * i] = p.x
            pairs[2 * i + 1] = p.y
        }
        val fault = HeadshotResponseNative.sideFault(pairs)
        return if (fault == 0) null else Fault.values()[fault - 1]
    }

    /** Whether a measurement can be used: each side's reach is finite and at least the kind's [Limits.measureMin]. */
    fun measuredEnough(kind: Kind, neg: Double, pos: Double): Boolean = HeadshotResponseNative.measuredEnough(kind.wire, neg, pos)

    /**
     * How one axis responds. A side with no points is even (output = input). While [linked],
     * both directions use [pos], and [neg] is kept as it is. The default is the identity.
     * Throws [IllegalArgumentException] for a side of more than [MAX_POINTS]; check a side read
     * from storage with [sideFault] first. The lists are kept, not copied: give it lists that
     * do not change after.
     */
    data class Curve(
        val linked: Boolean = true,
        val pos: List<Point> = emptyList(),
        val neg: List<Point> = emptyList(),
    ) {
        init {
            require(pos.size <= MAX_POINTS && neg.size <= MAX_POINTS) { "headshot: a side holds at most $MAX_POINTS points, not ${maxOf(pos.size, neg.size)}" }
        }

        internal val wire: DoubleArray by lazy {
            val v = DoubleArray(HeadshotResponseNative.CURVE_VALUES)
            v[0] = if (linked) 1.0 else 0.0
            v[1] = pos.size.toDouble()
            v[2] = neg.size.toDouble()
            pos.forEachIndexed { i, p ->
                v[3 + 2 * i] = p.x
                v[4 + 2 * i] = p.y
            }
            neg.forEachIndexed { i, p ->
                v[3 + 2 * MAX_POINTS + 2 * i] = p.x
                v[4 + 2 * MAX_POINTS + 2 * i] = p.y
            }
            v
        }

        private inline fun edited(rule: (DoubleArray) -> Unit): Curve {
            val v = wire.copyOf()
            rule(v)
            return of(v)
        }

        /** What [value] becomes, before the app's gain. A value on an even side comes back bit for bit. */
        fun respond(value: Double): Double = HeadshotResponseNative.respond(wire, value)

        /**
         * The handles an editor shows for a side: the points the side is edited by ([pos] for
         * either side while linked), or for an even side one on the straight line at the kind's
         * [Limits.defaultHandle], which the first edit stores.
         */
        fun handles(kind: Kind, side: Side): List<Point> {
            val out = DoubleArray(2 * MAX_POINTS)
            val count = HeadshotResponseNative.handles(wire, kind.wire, side.wire, out)
            return List(count) { Point(out[2 * it], out[2 * it + 1]) }
        }

        /** The outermost handle of a side, which the two sliders read: x, and gain * y. */
        fun handle(kind: Kind, side: Side): Point = handles(kind, side).last()

        /**
         * Moves handle [index] of a side toward [x] and toward [shownY] (in output units), each
         * as far as it may go; null leaves that one as it is. x stays the kind's spacing from its
         * neighbours and from 0, a side's only point stays at or past [Limits.singlePointMin],
         * and the outermost stops at [Limits.input]. y stays from the point before's
         * ([Limits.minOutput] for the first) to the point after's, and the outermost stops at the
         * graph's top. On an even side this stores the handle. Throws
         * [IllegalArgumentException] for an [index] that is not one of [handles].
         */
        fun movePoint(kind: Kind, side: Side, index: Int, x: Double? = null, shownY: Double? = null, gain: Double): Curve =
            edited { HeadshotResponseNative.movePoint(it, kind.wire, side.wire, index, x ?: Double.NaN, shownY ?: Double.NaN, gain) }

        /** "How far you turn your head": the x of the side's outermost handle, held as [movePoint] holds it. */
        fun setReach(kind: Kind, side: Side, x: Double): Curve = edited { HeadshotResponseNative.setReach(it, kind.wire, side.wire, x) }

        /**
         * "How far you look in game": the outermost handle's y becomes [shown] / [gain], and no
         * lower than the point before's ([Limits.minOutput] for a side's only point). The
         * graph's top does not stop it.
         */
        fun setLook(kind: Kind, side: Side, shown: Double, gain: Double): Curve = edited { HeadshotResponseNative.setLook(it, kind.wire, side.wire, shown, gain) }

        /** "Same both ways". Turning it off gives [neg] a copy of [pos] when [neg] has no points. */
        fun setLinked(linked: Boolean): Curve = edited { HeadshotResponseNative.setLinked(it, linked) }

        /** The "Even" preset: the side has no points, which is the whole axis while linked. */
        fun makeEven(side: Side): Curve = edited { HeadshotResponseNative.makeEven(it, side.wire) }

        /**
         * The "Look N" preset: one point at the side's outermost x (the kind's
         * [Limits.defaultHandle] for an even side) with y = [look] / [gain], and no lower than
         * [Limits.minOutput].
         */
        fun lookPreset(kind: Kind, side: Side, look: Double, gain: Double): Curve = edited { HeadshotResponseNative.lookPreset(it, kind.wire, side.wire, look, gain) }

        /** Whether [addPoint] would add one. */
        fun canAddPoint(kind: Kind, side: Side): Boolean = HeadshotResponseNative.canAddPoint(wire, kind.wire, side.wire)

        /**
         * Adds a point on the curve in the middle of the widest gap in x, counting 0 as the first
         * x (an even side has its handle stored first), and gives the curve with the new point's
         * index. Null for a side with [MAX_POINTS], or whose widest gap is under twice the kind's
         * spacing.
         */
        fun addPoint(kind: Kind, side: Side): Edit? {
            val v = wire.copyOf()
            val selected = HeadshotResponseNative.addPoint(v, kind.wire, side.wire)
            return if (selected < 0) null else Edit(of(v), selected)
        }

        /** Whether the side has more than one point. */
        fun canRemovePoint(side: Side): Boolean = HeadshotResponseNative.canRemovePoint(wire, side.wire)

        /**
         * Removes point [index] of a side and gives the curve with the index of the outermost
         * left. Null for a side with one point or none. Throws [IllegalArgumentException] for an
         * [index] that is not one of the side's points.
         */
        fun removePoint(side: Side, index: Int): Edit? {
            val v = wire.copyOf()
            val selected = HeadshotResponseNative.removePoint(v, side.wire, index)
            return if (selected < 0) null else Edit(of(v), selected)
        }

        /**
         * A measurement used both ways: linked, with [pos] reaching the smaller of the two. The
         * reach is held to the kind's [Limits.input], and every point's x and y are scaled by the
         * same factor, the new reach over the outermost x, so the side keeps its shape. An even
         * side becomes one point on the straight line. Throws [IllegalArgumentException] where [measuredEnough] is false.
         */
        fun measureBoth(kind: Kind, neg: Double, pos: Double): Curve = edited { HeadshotResponseNative.measureBoth(it, kind.wire, neg, pos) }

        /** A measurement used each way: not linked (as [setLinked] leaves it), each side reaching its own, as [measureBoth] moves one. */
        fun measureEach(kind: Kind, neg: Double, pos: Double): Curve = edited { HeadshotResponseNative.measureEach(it, kind.wire, neg, pos) }

        /**
         * The curve as a graph draws it, written to [out] as pairs of x and y: [out]'s size / 2
         * inputs evenly spaced from the kind's -input to input, each with its output's size at
         * [gain], held to the graph's top. Throws [IllegalArgumentException] for an [out] that
         * is not two pairs or more, or a [gain] that is not finite and above 0.
         */
        fun sample(kind: Kind, gain: Double, out: DoubleArray) = HeadshotResponseNative.sample(wire, kind.wire, gain, out)

        internal companion object {
            fun of(v: DoubleArray): Curve {
                val side = { from: Int, count: Int -> List(count) { Point(v[from + 2 * it], v[from + 2 * it + 1]) } }
                return Curve(v[0] != 0.0, side(3, v[1].toInt()), side(3 + 2 * MAX_POINTS, v[2].toInt()))
            }
        }
    }
}

/** The native methods of crates/headshot-jni's response module. Use [HeadshotResponse]. */
internal object HeadshotResponseNative {
    init {
        System.loadLibrary("headshot_jni")
    }

    /** A curve: linked (1 or 0), how many points pos has, how many neg has, then pos as five pairs of x and y, then neg. */
    const val CURVE_VALUES = 23
    const val LIMITS_VALUES = 7

    @JvmStatic external fun respond(curve: DoubleArray, value: Double): Double
    /** [points] as pairs of x and y. 0, or a [HeadshotResponse.Fault]'s place counted from 1. */
    @JvmStatic external fun sideFault(points: DoubleArray): Int
    @JvmStatic external fun limits(kind: Int, out: DoubleArray)
    /** Writes the handles to [out] as pairs of x and y, and returns how many. */
    @JvmStatic external fun handles(curve: DoubleArray, kind: Int, side: Int, out: DoubleArray): Int
    /** Each rule below writes the curve it gives over [curve]. NaN for [x] or [shownY] leaves that one as it is. */
    @JvmStatic external fun movePoint(curve: DoubleArray, kind: Int, side: Int, index: Int, x: Double, shownY: Double, gain: Double)
    @JvmStatic external fun setReach(curve: DoubleArray, kind: Int, side: Int, x: Double)
    @JvmStatic external fun setLook(curve: DoubleArray, kind: Int, side: Int, shown: Double, gain: Double)
    @JvmStatic external fun setLinked(curve: DoubleArray, linked: Boolean)
    @JvmStatic external fun makeEven(curve: DoubleArray, side: Int)
    @JvmStatic external fun lookPreset(curve: DoubleArray, kind: Int, side: Int, look: Double, gain: Double)
    @JvmStatic external fun canAddPoint(curve: DoubleArray, kind: Int, side: Int): Boolean
    /** The new point's index, or -1 with [curve] untouched. */
    @JvmStatic external fun addPoint(curve: DoubleArray, kind: Int, side: Int): Int
    @JvmStatic external fun canRemovePoint(curve: DoubleArray, side: Int): Boolean
    /** The outermost point's index, or -1 with [curve] untouched. */
    @JvmStatic external fun removePoint(curve: DoubleArray, side: Int, index: Int): Int
    @JvmStatic external fun measuredEnough(kind: Int, neg: Double, pos: Double): Boolean
    @JvmStatic external fun measureBoth(curve: DoubleArray, kind: Int, neg: Double, pos: Double)
    @JvmStatic external fun measureEach(curve: DoubleArray, kind: Int, neg: Double, pos: Double)
    @JvmStatic external fun sample(curve: DoubleArray, kind: Int, gain: Double, out: DoubleArray)
    /** Writes the curve of the preset at place [preset] for the axis at place [axis] to [out]. */
    @JvmStatic external fun presetCurve(preset: Int, axis: Int, out: DoubleArray)
    /** [curves] is six curves, one after another in the axes' order. The preset's place, or -1. */
    @JvmStatic external fun presetMatching(curves: DoubleArray): Int
}
