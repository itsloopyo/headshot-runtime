// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// The head from ARKit's face tracking, relative to a centre the player is guided to hold still
// for, and smoothed: the headshot crate's arkit module (crates/headshot-ffi) for a Swift app.
//
// The app runs the ARSession, with ARFaceTrackingConfiguration and the default world alignment
// (gravity), and gives each frame that has a tracked face to `step`. It shows a prompt to hold
// still while `Step.pending` is set, tells the player and the game when `Step.centre` is
// `.taken`, and calls `sessionReset` each time it runs the session with `.resetTracking`.
//
// The head's turns are read about gravity however the device is tipped: with that alignment
// ARKit's world y is the vertical, which is the C API's default camera up
// (headshot_arkit_set_camera_up), so the tracker gives none.
//
// A tracker is used from one queue.

import ARKit
import HeadshotFFI
import QuartzCore
import simd

public final class HeadTracker {
    public enum Engine: Int32 {
        case accela = 1
        case oneEuro = 2
        case headlock = 3

        @available(*, deprecated, renamed: "headlock")
        public static let hold = Engine.headlock

        /// The name to show the user.
        public var label: String { String(cString: headshot_engine_label(rawValue)) }
    }

    /// Why a recenter was asked for.
    public enum Reason: Int32 {
        case manual = 1
        case trackingStart = 2
        case appForeground = 3
        case rotation = 4
        case deviceMoved = 5
        case faceReacquired = 6
        case headphonesChanged = 7
    }

    /// Whether a frame took a centre: `.silently` on a session's first frame, which the player
    /// is not told of, and `.taken` for the recenter that was pending.
    public enum Centre: Equatable {
        case kept
        case silently
        case taken(Reason)
    }

    /// A head on OpenTrack's axes: centimetres and degrees.
    public struct Pose {
        public var x, y, z: Double
        public var yaw, pitch, roll: Double
        public var quaternion: simd_quatf
    }

    public struct Step {
        public let pose: Pose
        public let centre: Centre
        /// The recenter now waiting on a still head.
        public let pending: Reason?
    }

    private let handle: OpaquePointer

    /// The runtime's smoothing, what a tracker runs until told otherwise.
    public static let defaultSmoothing: HeadshotSmoothing = {
        var s = HeadshotSmoothing()
        headshot_default_smoothing(&s)
        return s
    }()

    /// Each filter's numbers as `smoothing` sets them, for an app that shows them to be set by
    /// hand. `vision` for Apple Vision's poses on a device with no TrueDepth camera.
    public static func filters(smoothing: Double, vision: Bool) -> HeadshotArkitFilters {
        precondition(smoothing.isFinite, "the smoothing is a finite number, not \(smoothing)")
        var filters = HeadshotArkitFilters()
        let set = headshot_arkit_filters_for(smoothing, vision, &filters)
        precondition(set)
        return filters
    }

    /// `smoothing` is from 0, none at all, to 1, the heaviest, and finite. Headlock's other settings
    /// are the runtime's.
    public init(engine: Engine = Engine(rawValue: HeadTracker.defaultSmoothing.engine)!, smoothing: Double = HeadTracker.defaultSmoothing.knob) {
        precondition(smoothing.isFinite, "the smoothing is a finite number, not \(smoothing)")
        handle = headshot_arkit_new(engine.rawValue, smoothing)
    }

    deinit {
        headshot_arkit_free(handle)
    }

    /// Headlock's other settings go back to the runtime's.
    public func setSmoothing(engine: Engine, smoothing: Double) {
        let set = headshot_arkit_set_smoothing(handle, engine.rawValue, smoothing)
        precondition(set)
    }

    /// Every smoothing setting at once, each knob from 0 to 1.
    public func setSmoothing(_ smoothing: HeadshotSmoothing) {
        var smoothing = smoothing
        let set = headshot_arkit_set_all_smoothing(handle, &smoothing)
        precondition(set)
    }

    /// As `setSmoothing`, with each filter's numbers as given and not as `smoothing` would set
    /// them. `smoothing` still says whether there is any: at 0 the pose is as read. `engine` is
    /// Accela or One Euro, each of the filters' numbers is finite and 0 or more, and One Euro's min
    /// cutoff and beta are not both 0.
    public func setFilters(engine: Engine, smoothing: Double, filters: HeadshotArkitFilters) {
        var filters = filters
        let set = headshot_arkit_set_filters(handle, engine.rawValue, smoothing, &filters)
        precondition(set)
    }

    /// The next tracked frame is taken as the centre, silently, with nothing else changed: for
    /// tracking started on a session already running.
    public func centreOnNextFrame() {
        headshot_arkit_take_next_frame(handle)
    }

    /// Whether a session asks for its own recenter a second and a half in. On unless turned off.
    public func setSessionStartRecenter(_ on: Bool) {
        headshot_arkit_set_session_start_recenter(handle, on)
    }

    /// The session was run with `.resetTracking`: the next tracked frame is taken as the centre.
    public func sessionReset() {
        headshot_arkit_session_reset(handle)
    }

    public func recenter(_ reason: Reason = .manual, now: TimeInterval = CACurrentMediaTime()) {
        let asked = headshot_arkit_recenter(handle, reason.rawValue, Self.ns(now))
        precondition(asked)
    }

    /// The screen turned to another orientation.
    public func screenTurned(now: TimeInterval = CACurrentMediaTime()) {
        headshot_arkit_turned(handle, Self.ns(now))
    }

    public var pending: Reason? {
        Reason(rawValue: headshot_arkit_pending(handle))
    }

    /// One frame with a tracked face. `rotation`, when given, is used in place of the face
    /// anchor's own, on OpenTrack's axes: the head's turn as headphones read it.
    public func step(frame: ARFrame, face: ARFaceAnchor, rotation: simd_quatf? = nil, now: TimeInterval = CACurrentMediaTime()) -> Step {
        Self.floats(of: frame.camera.transform) { headshot_arkit_set_device(handle, $0) }
        var raw = Self.floats(of: face.transform) { headshot_arkit_face_pose($0) }
        if let rotation {
            raw.qw = rotation.real
            raw.qx = rotation.imag.x
            raw.qy = rotation.imag.y
            raw.qz = rotation.imag.z
        }
        let step = headshot_arkit_step(handle, &raw, Self.ns(frame.timestamp), Self.ns(now))
        let p = step.pose
        let centre: Centre
        switch step.taken {
        case HEADSHOT_TAKEN_SILENTLY: centre = .silently
        case HEADSHOT_TAKEN_FOR_REASON: centre = .taken(Reason(rawValue: step.taken_reason)!)
        default: centre = .kept
        }
        return Step(
            pose: Pose(x: p.x, y: p.y, z: p.z, yaw: p.yaw, pitch: p.pitch, roll: p.roll, quaternion: simd_quatf(ix: p.qx, iy: p.qy, iz: p.qz, r: p.qw)),
            centre: centre,
            pending: Reason(rawValue: step.pending)
        )
    }

    /// The face anchor's rotation on OpenTrack's axes, as `step` reads it.
    public static func rotation(of face: ARFaceAnchor) -> simd_quatf {
        let p = floats(of: face.transform) { headshot_arkit_face_pose($0) }
        return simd_quatf(ix: p.qx, iy: p.qy, iz: p.qz, r: p.qw)
    }

    private static func ns(_ seconds: TimeInterval) -> Int64 {
        Int64((seconds * 1e9).rounded())
    }

    private static func floats<T>(of matrix: simd_float4x4, _ body: (UnsafePointer<Float>) -> T) -> T {
        withUnsafeBytes(of: matrix) { body($0.baseAddress!.assumingMemoryBound(to: Float.self)) }
    }
}
