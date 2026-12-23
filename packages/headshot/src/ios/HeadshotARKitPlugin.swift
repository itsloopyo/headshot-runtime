// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// The tracker in an iOS or iPadOS app built with Capacitor: Apple's own face tracking (ARKit),
// in place of the Headshot nets. It speaks the native tracker's lines (crates/headshot-native,
// src/native.ts), so the page reaches it through the same NativeHost (src/arkit.ts gives one)
// and gets the same poses: OpenTrack's axes, centimetres and degrees, relative to a centre
// taken when the head first holds still or at a recenter.
//
// The centre, the pose's axes, its levelling by gravity and the AirPods' turn are the headshot
// crate's (handheld.rs), reached through its C ABI: the app links HeadshotFFI, the product of
// that name in the runtime's swift/HeadshotARKit package.
//
// ARKit reads the face with the front camera on the Neural Engine, at the camera's rate,
// beside whatever the page draws; it needs an A12 chip or later (every iPad and iPhone that
// runs iPadOS/iOS 26). The app registers the plugin.
//
// With AirPods (or Beats) that track the head connected, the head's turn is read from them
// instead (Core Motion's headphone motion, which needs NSMotionUsageDescription in the app's
// Info.plist): their gyros answer sooner than a camera can and do not lose a head turned far
// away. The position is ARKit's still, so a pose waits for the face all the same.

import ARKit
import Capacitor
import CoreMotion
import Foundation
import HeadshotFFI
import QuartzCore
import UIKit

@objc(HeadshotARKitPlugin)
public class HeadshotARKitPlugin: CAPPlugin, CAPBridgedPlugin, ARSessionDelegate, CMHeadphoneMotionManagerDelegate {
    public let identifier = "HeadshotARKitPlugin"
    public let jsName = "HeadshotARKit"
    public let pluginMethods: [CAPPluginMethod] = [
        CAPPluginMethod(name: "open", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "send", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "close", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "cameras", returnType: CAPPluginReturnPromise),
    ]

    private static let camera: [String: Any] = ["id": "arkit-front", "label": "Front camera (ARKit)"]
    private var session: ARSession?
    private var started = false
    private var tracker = headshot_handheld_new()
    /** The orientation of the app's window, which the camera's frame is turned to. */
    private var orientation: UIInterfaceOrientation = .portrait
    private var frames: [TimeInterval] = []
    private let headphones = CMHeadphoneMotionManager()
    /** When the AirPods last read (CACurrentMediaTime). */
    private var heardAt: TimeInterval?
    /** How old the AirPods' last reading may be for a pose to take its turn from them. */
    private static let heardSeconds = 0.1

    deinit {
        headshot_handheld_free(tracker)
    }

    private static func ns(_ seconds: TimeInterval) -> Int64 {
        Int64((seconds * 1e9).rounded())
    }

    // MARK: - The NativeHost's end

    @objc func open(_ call: CAPPluginCall) {
        DispatchQueue.main.async {
            self.stop()
            guard ARFaceTrackingConfiguration.isSupported else { return call.resolve(["available": false]) }
            call.resolve(["available": true])
            self.write(["type": "ready", "version": "arkit"])
        }
    }

    @objc func cameras(_ call: CAPPluginCall) {
        call.resolve(["cameras": ARFaceTrackingConfiguration.isSupported ? [Self.camera] : NSNull()])
    }

    @objc func close(_ call: CAPPluginCall) {
        DispatchQueue.main.async {
            self.stop()
            call.resolve()
        }
    }

    @objc func send(_ call: CAPPluginCall) {
        guard let line = call.getString("line"), let data = line.data(using: .utf8),
              let m = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any], let type = m["type"] as? String
        else { return call.reject("headshot: a line for the ARKit tracker that is not a JSON object with a type") }
        call.resolve()
        DispatchQueue.main.async { self.take(type, m) }
    }

    private func take(_ type: String, _ m: [String: Any]) {
        switch type {
        case "start": start()
        case "recenter": headshot_handheld_recenter(tracker, Self.ns(CACurrentMediaTime()))
        case "centre":
            if let kept = m["centre"] as? String, !kept.utf8.contains(0), headshot_handheld_restore(tracker, kept) {
                write(["type": "centre-set"])
            } else {
                write(["type": "centre-refused", "message": "the ARKit tracker cannot read that centre"])
            }
        // ARKit's poses are its own, steady already, and read at its own field of view.
        case "fov", "smoothing": break
        default: write(["type": "error", "message": "the ARKit tracker was sent a line of type \(type), which it does not know"])
        }
    }

    private func start() {
        // (A start after one that failed, or any start without a close: the session before is put away first, and a
        // recenter asked of it is not carried into this one, which takes a fresh centre.)
        stop()
        headshot_handheld_free(tracker)
        tracker = headshot_handheld_new()
        guard ARFaceTrackingConfiguration.isSupported else {
            return write(["type": "start-failed", "message": "this device has no face tracking (ARKit needs an A12 chip or later)"])
        }
        let configuration = ARFaceTrackingConfiguration()
        configuration.maximumNumberOfTrackedFaces = 1
        configuration.isLightEstimationEnabled = false
        configuration.worldAlignment = .gravity
        if let best = ARFaceTrackingConfiguration.supportedVideoFormats.max(by: { $0.framesPerSecond < $1.framesPerSecond }) {
            configuration.videoFormat = best
        }
        let session = ARSession()
        session.delegate = self
        self.session = session
        started = false
        frames = []
        orientation = currentOrientation()
        session.run(configuration, options: [.resetTracking, .removeExistingAnchors])
        listenToHeadphones()
    }

    private func listenToHeadphones() {
        forgetHeadphones()
        // (iOS ends an app that reads motion without saying why in its Info.plist: an app without it has no AirPods.)
        guard Bundle.main.object(forInfoDictionaryKey: "NSMotionUsageDescription") != nil else { return }
        guard headphones.isDeviceMotionAvailable, !headphones.isDeviceMotionActive else { return }
        headphones.delegate = self
        // (On the main queue, where ARKit's frames are read: they are few, and small.)
        headphones.startDeviceMotionUpdates(to: .main) { [weak self] motion, _ in
            guard let self, let motion else { return }
            let q = motion.attitude.quaternion
            var attitude = [q.x, q.y, q.z, q.w]
            headshot_handheld_set_headphones(self.tracker, &attitude)
            self.heardAt = CACurrentMediaTime()
        }
    }

    private func forgetHeadphones() {
        heardAt = nil
        headshot_handheld_set_headphones(tracker, nil)
    }

    public func headphoneMotionManagerDidDisconnect(_ manager: CMHeadphoneMotionManager) {
        // (Their frame may be another when they come back: they are centred afresh then.)
        DispatchQueue.main.async { self.forgetHeadphones() }
    }

    private func stop() {
        session?.pause()
        if headphones.isDeviceMotionActive { headphones.stopDeviceMotionUpdates() }
        forgetHeadphones()
        session?.delegate = nil
        session = nil
        started = false
    }

    private func write(_ m: [String: Any]) {
        guard let data = try? JSONSerialization.data(withJSONObject: m), let line = String(data: data, encoding: .utf8) else { return }
        notifyListeners("line", data: ["line": line])
    }

    private func currentOrientation() -> UIInterfaceOrientation {
        (bridge?.viewController?.view.window?.windowScene?.interfaceOrientation) ?? .portrait
    }

    // MARK: - ARKit

    public func session(_ session: ARSession, didFailWithError error: Error) {
        guard session === self.session else { return }
        let message = (error as? ARError)?.code == .cameraUnauthorized ? "the app has not been let use the camera (Settings, Privacy, Camera)" : error.localizedDescription
        write(["type": started ? "ended" : "start-failed", "message": message])
        stop()
    }

    public func sessionWasInterrupted(_ session: ARSession) {
        // (The app put in the background, or the camera taken by another: frames stop, and the
        // head is said to be lost until they come again.)
        guard session === self.session, started else { return }
        write(["type": "frame", "read": true, "pose": NSNull(), "centre": NSNull(), "kept": NSNull(), "tracking": false, "status": NSNull(), "sentMs": CACurrentMediaTime() * 1000, "sentWallMs": Date().timeIntervalSince1970 * 1000])
    }

    public func session(_ session: ARSession, didUpdate frame: ARFrame) {
        guard session === self.session else { return }
        if !started {
            started = true
            let size = frame.camera.imageResolution
            write(["type": "started", "camera": Self.camera, "width": Int(size.width), "height": Int(size.height), "fps": ARFaceTrackingConfiguration.supportedVideoFormats.map(\.framesPerSecond).max() ?? 60])
        }
        // The window turned over (the iPad flipped end for end): the head is seen through another view, so the centre
        // is taken afresh, from the next frame with a face, or once the head holds still if none comes in time.
        let turned = currentOrientation()
        if turned != orientation {
            orientation = turned
            headshot_handheld_turned(tracker, Self.ns(CACurrentMediaTime()))
        }
        let now = frame.timestamp
        frames.append(now)
        frames.removeAll { now - $0 > 1 }

        let face = frame.anchors.compactMap { $0 as? ARFaceAnchor }.first(where: \.isTracked)
        // The head in the camera's frame, turned as the window is (and mirrored, as the front camera's picture is shown):
        // x to the right of whoever faces the screen, y up, z from them toward the screen.
        let view = frame.camera.viewMatrix(for: orientation)
        let head = face.map { view * $0.transform }
        // The world's y is up by gravity (the session's default alignment), so the camera's up in the view's frame is
        // the view matrix's column 1: the leans and the turn are read about the vertical however the device is tipped.
        var up = [Double(view.columns.1.x), Double(view.columns.1.y), Double(view.columns.1.z)]
        let levelled = headshot_handheld_set_camera_up(tracker, &up)
        precondition(levelled, "headshot: ARKit's view matrix gave no up")
        let clock = CACurrentMediaTime()
        let fresh = heardAt.map { clock - $0 < Self.heardSeconds } ?? false
        let step: HeadshotHandheldStep
        if let head {
            step = withUnsafeBytes(of: head) { headshot_handheld_step(tracker, $0.bindMemory(to: Float.self).baseAddress, Self.ns(now), Self.ns(clock), fresh) }
        } else {
            step = headshot_handheld_step(tracker, nil, Self.ns(now), Self.ns(clock), fresh)
        }
        var centreSaid: Any = NSNull()
        var kept: Any = NSNull()
        if step.centre == HEADSHOT_CENTRE_TAKEN {
            centreSaid = "taken"
            var buffer = [CChar](repeating: 0, count: 1024)
            let length = headshot_handheld_kept(tracker, &buffer, buffer.count)
            precondition(length > 0 && length < buffer.count, "headshot: a centre just taken that cannot be kept")
            kept = String(decoding: buffer[..<length].map { UInt8(bitPattern: $0) }, as: UTF8.self)
        } else if step.centre == HEADSHOT_CENTRE_MISSED {
            centreSaid = "missed"
        }
        var pose: Any = NSNull()
        if step.has_pose {
            let p = step.pose
            pose = [
                "x": p.x, "y": p.y, "z": p.z, "yaw": p.yaw, "pitch": p.pitch, "roll": p.roll,
                "qw": Double(p.qw), "qx": Double(p.qx), "qy": Double(p.qy), "qz": Double(p.qz),
                "captureMs": frame.timestamp * 1000, "recentered": step.recentered,
            ] as [String: Any]
        }
        let fromHeadphones = step.from_headphones
        let size = frame.camera.imageResolution
        let status: [String: Any] = [
            "tracking": head != nil, "frame_width": Int(size.width), "frame_height": Int(size.height), "roi": NSNull(), "localizer": NSNull(),
            "localizer_score": 0, "head": NSNull(), "rate_hz": frames.count, "pace_hz": frames.count, "camera_hz": frames.count, "behind": false,
            "pose_ms": 0, "localizer_ms": 0, "latency_p50_ms": 0, "latency_p95_ms": 0, "headphones": fromHeadphones,
        ]
        write(["type": "frame", "read": true, "pose": pose, "centre": centreSaid, "kept": kept, "lockOn": headshot_handheld_lock_on(tracker), "tracking": head != nil, "status": status, "sentMs": CACurrentMediaTime() * 1000, "sentWallMs": Date().timeIntervalSince1970 * 1000])
    }
}
