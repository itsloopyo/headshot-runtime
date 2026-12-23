// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// The tracker on macOS as Apple's Vision framework reads the head, in place of the Headshot
// nets: a program of its own, started by an app as the native tracker is (crates/headshot-native)
// and speaking its lines, so the page reaches it through the same NativeHost and gets the same
// poses: OpenTrack's axes, centimetres and degrees, centred and smoothed.
//
//     headshot-vision                      (lines of JSON in on standard input, out on standard output)
//     headshot-vision cameras
//     headshot-vision bench <picture>      (a face in a still picture, moved by known amounts: no camera)
//     headshot-vision bench-face <obj>     (a face mesh drawn at known poses: no camera)
//     headshot-vision capture <dir> [s]    (the camera recorded as the pipeline reads it, for replay; the tilt unmeasured)
//     headshot-vision replay <dir>         (the pipeline again over a recording)
//     headshot-vision face-model <obj>     (Vision's landmarks on a face mesh drawn ahead, as JSON: for the fitted model)
//
// HEADSHOT_VISION_TRACE=1 traces every frame on standard error: Vision's angles, how the pose was read, the fit, the
// raw pose handed to the core and its output.
//
// Vision finds the face (VNDetectFaceRectanglesRequest) and its landmarks
// (VNDetectFaceLandmarksRequest, revision 3), on the Neural Engine. 61 of the landmarks (the eyes,
// brows, nose, nose crest, the median line (not the chin) and the outer lips) are handed with
// the frame's luma to the Headshot tracker's own pipeline (crates/headshot-ffi, linked in), which
// fits them (robustly) to an average face for the raw pose, with Vision's own yaw taking half a
// share near ahead and its angles standing in only where the fit fails, and from there does what
// the Headshot tracker does with its pose: the picture's change and the face's registered motion
// for its signals, the jump gate, steadying, centring (its still rule and recenter window) and
// smoothing (Headlock, then the chosen filter), on the same commands, keeping centres as the native
// tracker keeps them.
//
// HEADSHOT_VISION_SIGNS="yaw,pitch,roll,x" (each 1 or -1) turns any of those over without a
// rebuild; each frame's status carries how the pose was read and the raw pose (`read`, `raw`).
//
// The camera's tilt is measured from its first frames and at each recenter, and the centre levelled by it, as the native tracker does, with
// the same `camera-tilt` line: the pipeline picks the frames and makes the net's input from each, and fits the camera
// to the net's fields; the net (GeoCalib's, under CC BY 4.0) is a Core ML program in geocalib/ beside this program,
// run here (`Tilt`). HEADSHOT_CAMERA_TILT=off leaves it unmeasured, and `capture` never measures it.

import AVFoundation
import CoreML
import CoreMedia
import Foundation
import ImageIO
import Vision

// MARK: - Lines

/// Every line is written from this queue, as is all the tracker's state kept: the camera's frames are given on it, and
/// the commands read are put on it. It runs at the user's own priority, as head tracking is what the player feels most.
let queue = DispatchQueue(label: "headshot-vision", qos: .userInteractive)

func say(_ m: [String: Any]) {
    sayLine(json(m))
}

/// The message of an error line, for the tools that read frames themselves; nil for any other line.
func errorIn(_ line: String) -> String? {
    guard let m = (try? JSONSerialization.jsonObject(with: Data(line.utf8))) as? [String: Any], m["type"] as? String == "error" else { return nil }
    return m["message"] as! String
}

/// A line of the program's own values, which JSON always holds.
func json(_ m: [String: Any]) -> String {
    String(decoding: try! JSONSerialization.data(withJSONObject: m), as: UTF8.self)
}

func sayLine(_ line: String) {
    FileHandle.standardOutput.write((line + "\n").data(using: .utf8)!)
}

func tell(_ s: String) {
    FileHandle.standardError.write("headshot-vision: \(s)\n".data(using: .utf8)!)
}

/// Seconds on the host's clock, which the camera's frames are timed on too.
func hostNow() -> Double {
    CMTimeGetSeconds(CMClockGetTime(CMClockGetHostTimeClock()))
}

func ns(_ seconds: Double) -> Int64 {
    Int64((seconds * 1e9).rounded())
}

/// A line the pipeline gave, as a String; the pipeline's copy is freed.
func taken(_ s: UnsafeMutablePointer<CChar>?) -> String? {
    guard let s else { return nil }
    defer { hs_string_free(s) }
    return String(cString: s)
}

// MARK: - Cameras

func devices() -> [AVCaptureDevice] {
    var types: [AVCaptureDevice.DeviceType] = [.builtInWideAngleCamera]
    if #available(macOS 14.0, *) {
        types += [.external, .continuityCamera]
    } else {
        types.append(.externalUnknown)
    }
    return AVCaptureDevice.DiscoverySession(deviceTypes: types, mediaType: .video, position: .unspecified).devices
}

/// The cameras, the system's default first.
func cameraList() -> [[String: String]] {
    var list = devices()
    if let first = AVCaptureDevice.default(for: .video), let at = list.firstIndex(where: { $0.uniqueID == first.uniqueID }) {
        list.insert(list.remove(at: at), at: 0)
    }
    return list.map { ["id": $0.uniqueID, "label": $0.localizedName] }
}

/// nil when this process may use the camera (asking the player first, if they have not been asked); otherwise why not.
func authorize() -> String? {
    var status = AVCaptureDevice.authorizationStatus(for: .video)
    if status == .notDetermined {
        let answered = DispatchSemaphore(value: 0)
        var allowed = false
        AVCaptureDevice.requestAccess(for: .video) { granted in
            allowed = granted
            answered.signal()
        }
        answered.wait()
        status = allowed ? .authorized : .denied
    }
    if status == .authorized { return nil }
    return status == .restricted
        ? "this Mac does not let apps use the camera (it is restricted, as by a device policy)"
        : "the app has not been let use the camera: allow it in System Settings > Privacy & Security > Camera. An app started from a terminal is asking for that terminal"
}

/// The camera's format to read: the fastest, up to 60 frames a second, and of those the smallest at least 640 wide
/// (Vision finds a face as well in it, and sooner).
func chooseFormat(_ device: AVCaptureDevice) -> (AVCaptureDevice.Format, CMTime, Double)? {
    let scored = device.formats.compactMap { f -> (AVCaptureDevice.Format, Double, Int32, CMTime)? in
        let size = CMVideoFormatDescriptionGetDimensions(f.formatDescription)
        // (A frame's time no shorter than a sixtieth of a second, and one the range has: any other the camera refuses. A
        // camera may give its 60 as a hair over it, 166666 x 100 ns, which is let pass at the range's slowest; a range
        // wholly faster than that is not taken.)
        let sixtieth = CMTime(value: 1, timescale: 60)
        guard let range = f.videoSupportedFrameRateRanges.filter({ $0.minFrameRate <= 60.5 }).max(by: { $0.maxFrameRate < $1.maxFrameRate }) else { return nil }
        let duration = CMTimeCompare(range.minFrameDuration, sixtieth) >= 0 ? range.minFrameDuration
            : CMTimeCompare(range.maxFrameDuration, sixtieth) >= 0 ? sixtieth : range.maxFrameDuration
        return (f, min(range.maxFrameRate, 60), size.width, duration)
    }
    let best = scored.max { a, b in
        if a.1 != b.1 { return a.1 < b.1 }
        // (At the same rate: one at least 640 wide over one narrower, then the narrower.)
        let (aw, bw) = (a.2 >= 640, b.2 >= 640)
        if aw != bw { return !aw }
        return a.2 > b.2
    }
    return best.map { ($0.0, $0.3, $0.1) }
}

// MARK: - Reading a frame

/// Signs the raw yaw, pitch, roll and x are taken with.
let signs: [Float] = {
    let given = ProcessInfo.processInfo.environment["HEADSHOT_VISION_SIGNS"]?.split(separator: ",").compactMap { Float($0.trimmingCharacters(in: .whitespaces)) }
    if let given, given.count == 4, given.allSatisfy({ $0 == 1 || $0 == -1 }) { return given }
    if given != nil { tell("HEADSHOT_VISION_SIGNS is four of 1 or -1 (yaw,pitch,roll,x): it is left aside") }
    return [1, 1, 1, 1]
}()

/// A frame read by Vision and taken through the pipeline.
final class Reader {
    let pipeline = hs_pipeline_new()!
    let rectangles: VNDetectFaceRectanglesRequest = {
        let r = VNDetectFaceRectanglesRequest()
        r.revision = VNDetectFaceRectanglesRequestRevision3
        return r
    }()
    let landmarks: VNDetectFaceLandmarksRequest = {
        let r = VNDetectFaceLandmarksRequest()
        r.revision = VNDetectFaceLandmarksRequestRevision3
        return r
    }()
    /** The face followed, to keep to it among others. */
    var last: CGRect?
    /** The face handed to the pipeline last, and its landmarks, for the bench to show. */
    var lastFace: HsFace?
    var lastPoints: [Float]?
    /** What Vision saw last. */
    var lastSeen: Seen?
    /** The milliseconds the last frame took: in Vision, and in all. */
    var visionMs = 0.0, frameMs = 0.0
    /** Where frames are recorded, for `capture`. */
    var recorder: Recorder?
    /** The camera's tilt, measured on the frames read (the tracker's, unless HEADSHOT_CAMERA_TILT=off). */
    var tilt: Tilt?

    deinit {
        hs_pipeline_free(pipeline)
    }

    /// A command line for the pipeline: its answer, if it has one.
    func command(_ line: String, at: Int64 = ns(hostNow())) -> String? {
        recorder?.commands.append(line)
        return taken(line.withCString { hs_pipeline_command(pipeline, $0, at) })
    }

    /// One frame, captured at `captureNs` and read at `nowNs`: its line. `status` is the program's own part of the frame's status.
    func read(_ pixels: CVPixelBuffer, captureNs: Int64, nowNs: Int64, status: [String: Any]) -> String {
        let t0 = hostNow()
        let seen: Seen?
        do {
            seen = try observe(pixels)
        } catch {
            return json(["type": "error", "message": "Vision could not read a frame: \(error.localizedDescription)"])
        }
        lastSeen = seen
        visionMs = (hostNow() - t0) * 1000
        let locked = CVPixelBufferLockBaseAddress(pixels, .readOnly)
        guard locked == kCVReturnSuccess else { return json(["type": "error", "message": "a camera frame's pixels could not be read (CVReturn \(locked))"]) }
        defer { CVPixelBufferUnlockBaseAddress(pixels, .readOnly) }
        let planar = CVPixelBufferIsPlanar(pixels)
        let base = planar ? CVPixelBufferGetBaseAddressOfPlane(pixels, 0) : CVPixelBufferGetBaseAddress(pixels)
        let stride = planar ? CVPixelBufferGetBytesPerRowOfPlane(pixels, 0) : CVPixelBufferGetBytesPerRow(pixels)
        let width = CVPixelBufferGetWidth(pixels), height = CVPixelBufferGetHeight(pixels)
        let luma = base.map { UnsafePointer($0.assumingMemoryBound(to: UInt8.self)) }
        recorder?.take(luma, stride: stride, width: width, height: height, captureNs: captureNs, nowNs: nowNs, seen: seen)
        let line = step(luma, stride: stride, width: width, height: height, captureNs: captureNs, nowNs: nowNs, seen: seen, status: status)
        if let tilt, let luma { tilt.frame(luma, stride: stride, width: width, height: height, nowNs: nowNs) }
        frameMs = (hostNow() - t0) * 1000
        if let r = recorder, !r.said(line, trace: trace(line, seen: seen, points: lastPoints)) { recorder = nil }
        return line
    }

    /// What Vision sees in a frame: the face followed (its box and angles) and its landmarks.
    func observe(_ pixels: CVPixelBuffer) throws -> Seen? {
        let width = Double(CVPixelBufferGetWidth(pixels)), height = Double(CVPixelBufferGetHeight(pixels))
        let handler = VNImageRequestHandler(cvPixelBuffer: pixels, orientation: .up)
        try handler.perform([rectangles])
        // The face nearest the one followed before, or the largest.
        let faces = rectangles.results ?? []
        let face = last.flatMap { l in faces.min { hypot($0.boundingBox.midX - l.midX, $0.boundingBox.midY - l.midY) < hypot($1.boundingBox.midX - l.midX, $1.boundingBox.midY - l.midY) } }
            ?? faces.max { $0.boundingBox.width * $0.boundingBox.height < $1.boundingBox.width * $1.boundingBox.height }
        last = face?.boundingBox
        guard let face else { return nil }
        landmarks.inputFaceObservations = [face]
        try handler.perform([landmarks])
        let box = face.boundingBox
        var seen = Seen(rect: [box.minX * width, (1 - box.maxY) * height, box.maxX * width, (1 - box.minY) * height],
                        angles: [face.yaw?.doubleValue ?? .nan, face.pitch?.doubleValue ?? .nan, face.roll?.doubleValue ?? .nan], regions: [:])
        if let l = landmarks.results?.first?.landmarks {
            let size = CGSize(width: width, height: height)
            let named: [(String, VNFaceLandmarkRegion2D?)] = [
                ("faceContour", l.faceContour), ("leftEye", l.leftEye), ("rightEye", l.rightEye), ("leftEyebrow", l.leftEyebrow),
                ("rightEyebrow", l.rightEyebrow), ("nose", l.nose), ("noseCrest", l.noseCrest), ("medianLine", l.medianLine),
                ("outerLips", l.outerLips), ("innerLips", l.innerLips), ("leftPupil", l.leftPupil), ("rightPupil", l.rightPupil),
            ]
            for (name, region) in named {
                if let region { seen.regions[name] = region.pointsInImage(imageSize: size).map { [Double($0.x), height - Double($0.y)] } }
            }
        }
        return seen
    }

    /// A frame's luma and what Vision saw in it, through the pipeline: its line.
    func step(_ luma: UnsafePointer<UInt8>?, stride: Int, width: Int, height: Int, captureNs: Int64, nowNs: Int64, seen: Seen?, status: [String: Any]) -> String {
        let hs = seen.map(Self.hsFace)
        (lastFace, lastPoints) = (hs?.0, hs?.1)
        var status = status
        status["vision_ms"] = visionMs
        status["vision_revision"] = [rectangles.revision, landmarks.revision]
        status["frame_ms"] = frameMs
        let statusLine = json(status)
        let sent = hostNow() * 1000
        let line = statusLine.withCString { s in
            guard case (var f, let points)? = hs else { return taken(hs_pipeline_frame(pipeline, luma, stride, width, height, captureNs, nowNs, nil, s, sent)) }
            guard let points else { return taken(hs_pipeline_frame(pipeline, luma, stride, width, height, captureNs, nowNs, &f, s, sent)) }
            return points.withUnsafeBufferPointer { b in
                f.points = b.baseAddress
                f.n_points = b.count
                return taken(hs_pipeline_frame(pipeline, luma, stride, width, height, captureNs, nowNs, &f, s, sent))
            }
        }
        // (The pipeline answers every call with a line, an error line for one it refuses.)
        let out = line!
        if traced { tell(trace(out, seen: seen, points: lastPoints)) }
        return out
    }

    /// The landmarks the pipeline fits, by Vision's region and how many points it has (crates/headshot-ffi/src/pnp.rs,
    /// POINTS and MODEL), and how many of them are taken: medianLine's last is the chin, on the face's outline.
    static let fitted: [(String, Int, Int)] = [
        ("leftEye", 6, 6), ("rightEye", 6, 6), ("leftEyebrow", 6, 6), ("rightEyebrow", 6, 6), ("nose", 8, 8), ("noseCrest", 6, 6),
        ("medianLine", 10, 9), ("outerLips", 14, 14),
    ]

    /// The face for the pipeline, in the frame's pixels (y down): its box and Vision's angles; and its landmarks, x then y
    /// each in `fitted`'s order (NaN for a region Vision gave otherwise than as the pipeline's model has it), nil where
    /// it gave none.
    static func hsFace(_ seen: Seen) -> (HsFace, [Float]?) {
        var hs = HsFace()
        hs.rect = (Float(seen.rect[0]), Float(seen.rect[1]), Float(seen.rect[2]), Float(seen.rect[3]))
        hs.angles = (Float(seen.angles[0]), Float(seen.angles[1]), Float(seen.angles[2]))
        hs.signs = (signs[0], signs[1], signs[2], signs[3])
        hs.points = nil
        hs.n_points = 0
        guard !seen.regions.isEmpty else { return (hs, nil) }
        var points: [Float] = []
        for (name, count, taken) in fitted {
            let region = seen.regions[name] ?? []
            if region.count == count {
                for p in region.prefix(taken) { points += [Float(p[0]), Float(p[1])] }
            } else {
                points += [Float](repeating: .nan, count: 2 * taken)
            }
        }
        return (hs, points)
    }
}

/// What Vision saw of the face in a frame, in the frame's pixels (y down): its box (left, top, right, bottom), its
/// angles (yaw, pitch, roll, radians, Vision's own signs; NaN where it gave none, kept as null) and its landmarks by
/// region.
struct Seen: Codable {
    var rect: [Double]
    var angles: [Double]
    var regions: [String: [[Double]]]

    init(rect: [Double], angles: [Double], regions: [String: [[Double]]]) {
        (self.rect, self.angles, self.regions) = (rect, angles, regions)
    }

    enum Keys: String, CodingKey { case rect, angles, regions }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        rect = try c.decode([Double].self, forKey: .rect)
        angles = try c.decode([Double?].self, forKey: .angles).map { $0 ?? .nan }
        regions = try c.decode([String: [[Double]]].self, forKey: .regions)
    }

    func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: Keys.self)
        try c.encode(rect, forKey: .rect)
        try c.encode(angles.map { $0.isFinite ? $0 : nil }, forKey: .angles)
        try c.encode(regions, forKey: .regions)
    }
}

/// HEADSHOT_VISION_TRACE=1: a line on standard error for every frame, of what Vision saw, how the pose was read and what
/// came of it.
let traced = ProcessInfo.processInfo.environment["HEADSHOT_VISION_TRACE"].map { !$0.isEmpty && $0 != "0" } ?? false

/// A frame's trace: Vision's angles (degrees, its own signs) and along the ray, the read (`landmarks` the fit, `held` the
/// last fit kept over a frame that would not fit, `angles` Vision's own), the fit's error in pixels and pose, the raw pose
/// handed to the core, the steadied pose, the output (yaw pitch roll x y z), the centre and how many points were given.
func trace(_ line: String, seen: Seen?, points given: [Float]?) -> String {
    let m = (try? JSONSerialization.jsonObject(with: Data(line.utf8))) as? [String: Any]
    let st = m?["status"] as? [String: Any]
    let f1 = { (v: [Double]) in v.map { String(format: "%.1f", $0) }.joined(separator: " ") }
    let vision = seen.map { f1($0.angles.map { $0 * 180 / .pi }) } ?? "-"
    let num = { (k: String) in (st?[k] as? [Any])?.compactMap { ($0 as? NSNumber)?.doubleValue } }
    let raw = num("raw").map(f1) ?? "-"
    let pose = (m?["pose"] as? [String: Any]).flatMap { p in ["yaw", "pitch", "roll", "x", "y", "z"].map { p[$0] as? Double } as? [Double] }.map(f1) ?? "-"
    let read = (st?["read"] as? String) ?? "none"
    let fit = (st?["fit_rms_px"] as? Double).map { String(format: "%.1f", $0) } ?? "-"
    let good = (st?["fit_good"] as? Bool) == true ? "good" : "bad"
    let fitPose = num("fit").map(f1) ?? "-"
    let ray = num("vision_ray_deg").map(f1) ?? "-"
    let steadied = num("steadied").map(f1) ?? "-"
    let centre = (st?["centred"] as? Bool) == true ? (num("centre_raw").map { "[" + f1($0) + "]" } ?? "kept") : "none"
    let points = given.map { "\($0.filter(\.isFinite).count / 2)" } ?? "-"
    let tracking = (m?["tracking"] as? Bool) == true ? "tracking" : "lost"
    return "vision [\(vision)] ray [\(ray)] read \(read) fit \(fit)px \(good) [\(fitPose)] raw [\(raw)] core-in [\(steadied)] out [\(pose)] \(tracking) centre \(centre) points \(points)"
}

/// A recording of the camera for `replay`: each frame's luma (`luma.bin`, the frames one after another, tight) and what
/// Vision saw in it with the line that was said (`frames.jsonl`), so the pipeline can be run again on it as it was.
final class Recorder {
    let luma: FileHandle
    let frames: FileHandle
    var entry: [String: Any] = [:]
    let seconds: Double
    let ends: Bool
    var began: Double?
    var count = 0
    var commands: [String] = []

    init(_ dir: String, seconds: Double, ends: Bool) throws {
        self.ends = ends
        try FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
        // (Made empty in place: a file replaced would leave another handle on it writing nowhere.)
        for name in ["luma.bin", "frames.jsonl"] { guard fclose(fopen(dir + "/" + name, "w")) == 0 else { throw CocoaError(.fileWriteUnknown) } }
        luma = try FileHandle(forWritingTo: URL(fileURLWithPath: dir + "/luma.bin"))
        frames = try FileHandle(forWritingTo: URL(fileURLWithPath: dir + "/frames.jsonl"))
        self.seconds = seconds
    }

    func take(_ base: UnsafePointer<UInt8>?, stride: Int, width: Int, height: Int, captureNs: Int64, nowNs: Int64, seen: Seen?) {
        guard let base else { return }
        if began == nil { began = hostNow() }
        var tight = Data(count: width * height)
        tight.withUnsafeMutableBytes { b in for y in 0..<height { memcpy(b.baseAddress! + y * width, base + y * stride, width) } }
        luma.write(tight)
        // (The commands given since the frame before, which are given again before this frame on replay.)
        entry = ["i": count, "width": width, "height": height, "captureNs": captureNs, "nowNs": nowNs, "wallMs": Date().timeIntervalSince1970 * 1000, "commands": commands]
        commands = []
        if let seen, let d = try? JSONEncoder().encode(seen) { entry["seen"] = try? JSONSerialization.jsonObject(with: d) }
        count += 1
    }

    /// The frame's line said, and its trace: whether the recording goes on. At its end the program ends if `ends`.
    func said(_ line: String, trace: String) -> Bool {
        entry["line"] = line
        entry["trace"] = trace
        if let d = try? JSONSerialization.data(withJSONObject: entry) { frames.write(d + Data("\n".utf8)) }
        let t = hostNow() - (began ?? hostNow())
        if count % 30 == 0 { tell(String(format: "recording: %.0f s of %.0f", t, seconds)) }
        guard t > seconds else { return true }
        try? luma.close()
        try? frames.close()
        tell("recorded \(count) frames")
        if ends { exit(0) }
        return false
    }
}

/// Runs the pipeline again over a recording, frame by frame as it was taken: each frame's trace on standard output. The
/// camera's tilt is not measured, as `capture` does not measure it. A recording made with HEADSHOT_VISION_RECORD is of
/// a tracker that does, so once that run levelled its centre the replay reads differently.
func replay(_ dir: String) {
    guard let text = try? String(contentsOfFile: dir + "/frames.jsonl", encoding: .utf8), let luma = FileHandle(forReadingAtPath: dir + "/luma.bin") else {
        tell("no recording in \(dir)")
        exit(1)
    }
    let reader = Reader()
    var first: Int64?
    for row in text.split(separator: "\n") {
        guard let m = (try? JSONSerialization.jsonObject(with: Data(row.utf8))) as? [String: Any], let w = m["width"] as? Int, let h = m["height"] as? Int,
              let at = (m["captureNs"] as? NSNumber)?.int64Value, let now = (m["nowNs"] as? NSNumber)?.int64Value else { continue }
        let frame = luma.readData(ofLength: w * h)
        guard frame.count == w * h else { break }
        let seen = m["seen"].flatMap { try? JSONSerialization.data(withJSONObject: $0) }.flatMap { try? JSONDecoder().decode(Seen.self, from: $0) }
        for c in (m["commands"] as? [String]) ?? [] {
            let answer = reader.command(c, at: at)
            print("        command \(c) -> \(answer ?? "-")")
        }
        let line = frame.withUnsafeBytes { b in
            reader.step(b.baseAddress!.assumingMemoryBound(to: UInt8.self), stride: w, width: w, height: h, captureNs: at, nowNs: now, seen: seen, status: [:])
        }
        if first == nil { first = at }
        print(String(format: "%6.2f s ", Double(at - first!) / 1e9) + trace(line, seen: seen, points: reader.lastPoints))
    }
}

// MARK: - The camera's tilt

/// HEADSHOT_CAMERA_TILT: on (unset or empty, as well) or off, as the native tracker takes it.
func cameraTiltOn() -> Result<Bool, TiltError> {
    switch ProcessInfo.processInfo.environment["HEADSHOT_CAMERA_TILT"] {
    case nil, "", "on": return .success(true)
    case "off": return .success(false)
    case let value?: return .failure(TiltError("HEADSHOT_CAMERA_TILT=\(value): it is on or off"))
    }
}

struct TiltError: Error, LocalizedError {
    let message: String
    init(_ message: String) { self.message = message }
    var errorDescription: String? { message }
}

/// The camera's tilt, measured as the native tracker measures it (crates/headshot-host, `watch_tilt`): the pipeline says
/// which frames to measure and gives the net's input for each (`hs_pipeline_tilt_frame`); the net runs here, one frame
/// at a time, at the background's priority so the head is read first; its fields go back to the pipeline
/// (`hs_pipeline_tilt_answer`), which fits the camera to them and, with enough, levels the centre. The net is loaded
/// with its first frame, for that frame's input size, and let go once the tilt is measured or the measuring fails.
/// At a recenter the pipeline measures it again.
final class Tilt {
    /// The tracker's pipeline: touched on `queue` only, as all of it is.
    let pipeline: OpaquePointer
    /// Where the programs are: geocalib/ beside this program, with their licence.
    let folder: URL
    private let work = DispatchQueue(label: "headshot-vision-tilt", qos: .background)
    /// The program loaded and its compiled folder, by its file's name: touched on `work` only.
    private var loaded: [String: (model: MLModel, compiled: URL)] = [:]

    init(pipeline: OpaquePointer, folder: URL) {
        (self.pipeline, self.folder) = (pipeline, folder)
    }

    /// A camera started (not a resume): its tilt is measured anew from its next frames.
    func start() {
        hs_pipeline_tilt_start(pipeline)
        say(["type": "camera-tilt-measuring"])
    }

    /// A frame read, on `queue`: sent to the net when the pipeline asks for it.
    func frame(_ luma: UnsafePointer<UInt8>, stride: Int, width: Int, height: Int, nowNs: Int64) {
        var input = HsTiltInput()
        if let line = taken(hs_pipeline_tilt_frame(pipeline, luma, stride, width, height, nowNs, &input)) { return said(line) }
        guard let data = input.data else { return }
        let (w, h, sent) = (input.width, input.height, input.sent)
        // (A copy, in rows with no padding: the pipeline's input is good only until the next call on it.)
        let copy = UnsafeMutablePointer<Float>.allocate(capacity: 3 * w * h)
        copy.update(from: data, count: 3 * w * h)
        let shape: [NSNumber] = [1, 3, h, w].map { NSNumber(value: $0) }
        let strides: [NSNumber] = [3 * h * w, h * w, w, 1].map { NSNumber(value: $0) }
        let array: MLMultiArray
        do {
            array = try MLMultiArray(dataPointer: copy, shape: shape, dataType: .float32, strides: strides,
                                     deallocator: { $0.deallocate() })
        } catch {
            copy.deallocate()
            return failed(sent, error)
        }
        work.async { self.measure(array, width: w, height: h, sent: sent) }
    }

    /// On `work`: the net's four fields for the input, handed back to the pipeline on `queue`.
    private func measure(_ input: MLMultiArray, width: Int, height: Int, sent: UInt64) {
        let fields: [[Float]]
        do {
            let out = try model(width: width, height: height).prediction(from: MLDictionaryFeatureProvider(dictionary: ["image": input]))
            let n = width * height
            fields = try [("up_field", 2 * n), ("up_confidence", n), ("latitude_field", n), ("latitude_confidence", n)].map { try dense(out, $0.0, count: $0.1) }
        } catch {
            return queue.async { self.failed(sent, error) }
        }
        queue.async {
            let line: String? = fields[0].withUnsafeBufferPointer { up in fields[1].withUnsafeBufferPointer { upConfidence in
                fields[2].withUnsafeBufferPointer { latitude in fields[3].withUnsafeBufferPointer { latitudeConfidence in
                    var f = HsTiltFields(width: width, height: height, up: up.baseAddress, up_confidence: upConfidence.baseAddress,
                                         latitude: latitude.baseAddress, latitude_confidence: latitudeConfidence.baseAddress)
                    return taken(hs_pipeline_tilt_answer(self.pipeline, sent, &f))
                } }
            } }
            if let line { self.said(line) }
        }
    }

    /// On `queue`: the net could not read the frame numbered `sent`.
    private func failed(_ sent: UInt64, _ error: Error) {
        if let line = taken(error.localizedDescription.withCString { hs_pipeline_tilt_failed(pipeline, sent, $0) }) { said(line) }
    }

    /// On `queue`: the pipeline's `camera-tilt` line, said once the tilt is measured or the measuring fails; the net goes.
    private func said(_ line: String) {
        sayLine(line)
        work.async { self.unload() }
    }

    /// On `work`: the program for an input of this size, compiled and loaded the first time it is asked for.
    private func model(width: Int, height: Int) throws -> MLModel {
        let name = "geocalib-pinhole-\(width)x\(height).mlpackage"
        if let have = loaded[name] { return have.model }
        let package = folder.appendingPathComponent(name)
        guard FileManager.default.fileExists(atPath: package.path) else {
            throw TiltError("there is no tilt net for a \(width)x\(height) input: \(package.path) is missing (tools/coreml_models.py writes it)")
        }
        // (Compiled to a temporary folder each time, removed when the net goes, as the native tracker's nets are:
        // crates/headshot-host/src/coreml.m.)
        let compiled = try MLModel.compileModel(at: package)
        let config = MLModelConfiguration()
        config.computeUnits = .cpuAndGPU
        do {
            let model = try MLModel(contentsOf: compiled, configuration: config)
            loaded[name] = (model, compiled)
            return model
        } catch {
            remove(compiled)
            throw error
        }
    }

    private func unload() {
        for (_, have) in loaded { remove(have.compiled) }
        loaded = [:]
    }

    private func remove(_ compiled: URL) {
        do {
            try FileManager.default.removeItem(at: compiled)
        } catch {
            tell("the tilt net's compiled copy \(compiled.path) was not removed: \(error.localizedDescription)")
        }
    }
}

/// An output of the net as `count` floats one after another, read in the array's own strides (Core ML may pad its rows).
func dense(_ out: MLFeatureProvider, _ name: String, count: Int) throws -> [Float] {
    guard let a = out.featureValue(for: name)?.multiArrayValue else { throw TiltError("the tilt net gave no \(name)") }
    guard a.dataType == .float32, a.count == count else {
        throw TiltError("the tilt net's \(name) is \(a.count) values of type \(a.dataType.rawValue), not \(count) of float32")
    }
    let shape = a.shape.map(\.intValue), strides = a.strides.map(\.intValue)
    let p = a.dataPointer.assumingMemoryBound(to: Float.self)
    var out = [Float](repeating: 0, count: count)
    var at = [Int](repeating: 0, count: shape.count)
    for i in 0..<count {
        out[i] = p[zip(at, strides).reduce(0) { $0 + $1.0 * $1.1 }]
        var k = shape.count - 1
        while k >= 0 {
            at[k] += 1
            if at[k] < shape[k] { break }
            at[k] = 0
            k -= 1
        }
    }
    return out
}

// MARK: - The tracker

final class Tracker: NSObject, AVCaptureVideoDataOutputSampleBufferDelegate {
    /** A camera that gives no frame for this long has stopped, whatever it says. */
    static let noFrameSeconds = 10.0

    let reader = Reader()
    /** Where the camera, once started, is recorded and for how long (HEADSHOT_VISION_RECORD). */
    var recordTo: (String, Double)?
    var session: AVCaptureSession?
    var info: [String: String]?
    var lastFrame = 0.0
    var given: [Double] = []
    var read: [Double] = []

    func take(_ m: [String: Any], line: String) {
        guard let type = m["type"] as? String else { return say(["type": "error", "message": "a line that is no command"]) }
        switch type {
        case "cameras": say(["type": "cameras", "cameras": cameraList()])
        case "start": start(m["cameraId"] as? String)
        // The centre, the field of view and the smoothing are the pipeline's, as they are the native tracker's.
        case "recenter", "centre", "fov", "smoothing":
            if let answer = reader.command(line) { sayLine(answer) }
        case "stop": finish()
        default: say(["type": "error", "message": "a command of type \(type), which the Vision tracker does not know"])
        }
    }

    func start(_ id: String?) {
        if session != nil { return say(["type": "start-failed", "message": "the tracker is already started"]) }
        opening.withLock { $0 = true }
        defer { opening.withLock { $0 = false } }
        if let why = authorize() { return say(["type": "start-failed", "message": why]) }
        guard let device = id.flatMap({ AVCaptureDevice(uniqueID: $0) }) ?? (id == nil ? AVCaptureDevice.default(for: .video) : nil) else {
            return say(["type": "start-failed", "message": id == nil ? "there is no camera" : "there is no camera \(id!)"])
        }
        guard let (format, duration, fps) = chooseFormat(device) else { return say(["type": "start-failed", "message": "the camera \(device.localizedName) offers no picture format at 60 frames a second or slower"]) }
        let session = AVCaptureSession()
        session.beginConfiguration()
        do {
            let input = try AVCaptureDeviceInput(device: device)
            guard session.canAddInput(input) else { throw NSError(domain: "headshot", code: 1, userInfo: [NSLocalizedDescriptionKey: "the camera cannot be read"]) }
            session.addInput(input)
            let output = AVCaptureVideoDataOutput()
            output.alwaysDiscardsLateVideoFrames = true
            output.videoSettings = [kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_420YpCbCr8BiPlanarFullRange]
            output.setSampleBufferDelegate(self, queue: queue)
            guard session.canAddOutput(output) else { throw NSError(domain: "headshot", code: 2, userInfo: [NSLocalizedDescriptionKey: "the camera's frames cannot be taken"]) }
            session.addOutput(output)
        } catch {
            session.commitConfiguration()
            return say(["type": "start-failed", "message": "the camera \(device.localizedName) did not open: \(error.localizedDescription)"])
        }
        session.commitConfiguration()
        // The format is set after the session is made up and held while it starts, or the session sets its own (as the
        // native tracker's camera does: crates/headshot-host/src/camera/macos.m).
        do {
            try device.lockForConfiguration()
        } catch {
            return say(["type": "start-failed", "message": "the camera \(device.localizedName) could not be set up: \(error.localizedDescription)"])
        }
        device.activeFormat = format
        device.activeVideoMinFrameDuration = duration
        device.activeVideoMaxFrameDuration = duration
        session.startRunning()
        device.unlockForConfiguration()
        self.session = session
        info = ["id": device.uniqueID, "label": device.localizedName]
        if let (dir, seconds) = recordTo {
            recordTo = nil
            let stamp = DateFormatter()
            stamp.dateFormat = "yyyyMMdd-HHmmss"
            let into = "\(dir)/\(stamp.string(from: Date()))-\(getpid())"
            do {
                reader.recorder = try Recorder(into, seconds: seconds, ends: false)
                tell("recording \(seconds) s into \(into)")
            } catch {
                tell("HEADSHOT_VISION_RECORD: \(into) could not be written: \(error.localizedDescription)")
            }
        }
        reader.last = nil
        reader.tilt?.start()
        given = []
        read = []
        lastFrame = hostNow()
        let size = CMVideoFormatDescriptionGetDimensions(format.formatDescription)
        say(["type": "started", "camera": info!, "width": Int(size.width), "height": Int(size.height), "fps": fps])
    }

    func stopCamera() {
        session?.stopRunning()
        session = nil
    }

    func finish() -> Never {
        stopCamera()
        exit(0)
    }

    /** Each second while the camera is on: that it still gives frames. */
    func watch() {
        guard session != nil, hostNow() - lastFrame > Self.noFrameSeconds else { return }
        stopCamera()
        say(["type": "ended", "message": "the camera gave no picture for \(Int(Self.noFrameSeconds)) s. On macOS this is what an app is given when it has not been let use the camera (System Settings > Privacy & Security > Camera), and what a camera that is asleep gives"])
    }

    func captureOutput(_ output: AVCaptureOutput, didDrop sampleBuffer: CMSampleBuffer, from connection: AVCaptureConnection) {
        given.append(hostNow())
    }

    func captureOutput(_ output: AVCaptureOutput, didOutput sampleBuffer: CMSampleBuffer, from connection: AVCaptureConnection) {
        guard session != nil, let pixels = CMSampleBufferGetImageBuffer(sampleBuffer) else { return }
        let now = hostNow()
        lastFrame = now
        given.append(now)
        given.removeAll { now - $0 > 1 }
        read.append(now)
        read.removeAll { now - $0 > 1 }
        // (Timed at its capture, on the host's clock as `sentMs` is; a stamp that is not on it is taken as now.)
        var capture = CMTimeGetSeconds(CMSampleBufferGetPresentationTimeStamp(sampleBuffer))
        if !capture.isFinite || abs(now - capture) > 1 { capture = now }
        let status: [String: Any] = [
            "frame_width": CVPixelBufferGetWidth(pixels), "frame_height": CVPixelBufferGetHeight(pixels), "roi": NSNull(), "localizer": NSNull(),
            "localizer_score": 0, "head": NSNull(), "rate_hz": read.count, "pace_hz": read.count, "camera_hz": given.count, "behind": false,
            "pose_ms": reader.frameMs, "localizer_ms": 0, "latency_p50_ms": 0, "latency_p95_ms": 0,
        ]
        sayLine(reader.read(pixels, captureNs: ns(capture), nowNs: ns(hostNow()), status: status))
    }
}

/// The camera is being asked for and opened, which holds the queue: the player may be looking at the system's question
/// of whether the app may use the camera. Input that closes meanwhile ends the program from the thread that reads it.
let opening = Mutex(false)

final class Mutex<T>: @unchecked Sendable {
    private var value: T
    private let lock = NSLock()
    init(_ value: T) { self.value = value }
    func withLock<R>(_ body: (inout T) -> R) -> R {
        lock.lock()
        defer { lock.unlock() }
        return body(&value)
    }
}

// MARK: - The bench

/// A face in a still picture, held still with the sensor's noise added, then rolled, moved across and brought nearer by
/// known amounts, each read as a camera frame at 30 a second: what the pipeline makes of it, and what each frame cost.
func bench(_ path: String) {
    guard let source = CGImageSourceCreateWithURL(URL(fileURLWithPath: path) as CFURL, nil), let image = CGImageSourceCreateImageAtIndex(source, 0, nil) else {
        tell("could not read \(path)")
        exit(1)
    }
    let (w, h) = (1280, 720)
    let reader = Reader()
    // (Steps: what is done to the picture over each stretch of frames.)
    struct Step { let name: String; let frames: Int; let roll: Double; let dx: Double; let scale: Double }
    let steps = [
        Step(name: "still", frames: 120, roll: 0, dx: 0, scale: 1),
        Step(name: "rolled 10 degrees counterclockwise in the picture", frames: 45, roll: 10, dx: 0, scale: 1),
        Step(name: "back, then moved 60 px to the picture's right", frames: 45, roll: 0, dx: 60, scale: 1),
        Step(name: "back, then brought 15% nearer", frames: 45, roll: 0, dx: 0, scale: 1.15),
    ]
    var (roll, dx, scale) = (0.0, 0.0, 1.0)
    var k = 0
    var vision: [Double] = [], whole: [Double] = []
    var grey = [UInt8](repeating: 0, count: w * h)
    var rng = SystemRandomNumberGenerator()
    let space = CGColorSpaceCreateDeviceGray()
    let fit = min(Double(w) / Double(image.width), Double(h) / Double(image.height)) * 0.9
    for step in steps {
        var outs: [[Double]] = [], raws: [[Double]] = [], points: [[Double]] = [], reads: [String: Int] = [:]
        for i in 0..<step.frames {
            // Over the first third of a step its change is made, and then held.
            let t = min(1, Double(i) / Double(step.frames / 3))
            let (r, x, s) = (roll + (step.roll - roll) * t, dx + (step.dx - dx) * t, scale + (step.scale - scale) * t)
            grey.withUnsafeMutableBytes { buf in
                let ctx = CGContext(data: buf.baseAddress, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w, space: space, bitmapInfo: CGImageAlphaInfo.none.rawValue)!
                ctx.setFillColor(gray: 0.5, alpha: 1)
                ctx.fill(CGRect(x: 0, y: 0, width: w, height: h))
                ctx.translateBy(x: CGFloat(Double(w) / 2 + x), y: CGFloat(h) / 2)
                ctx.rotate(by: CGFloat(r * .pi / 180))
                ctx.scaleBy(x: CGFloat(fit * s), y: CGFloat(fit * s))
                ctx.draw(image, in: CGRect(x: -image.width / 2, y: -image.height / 2, width: image.width, height: image.height))
            }
            // The sensor's noise: a couple of levels either way.
            for j in stride(from: 0, to: grey.count, by: 1) { grey[j] = UInt8(clamping: Int(grey[j]) + Int.random(in: -2...2, using: &rng)) }
            var pixels: CVPixelBuffer?
            CVPixelBufferCreate(nil, w, h, kCVPixelFormatType_OneComponent8, nil, &pixels)
            guard let pixels else { continue }
            CVPixelBufferLockBaseAddress(pixels, [])
            let row = CVPixelBufferGetBytesPerRow(pixels)
            let base = CVPixelBufferGetBaseAddress(pixels)!.assumingMemoryBound(to: UInt8.self)
            for y in 0..<h { grey.withUnsafeBufferPointer { _ = memcpy(base + y * row, $0.baseAddress! + y * w, w) } }
            CVPixelBufferUnlockBaseAddress(pixels, [])
            let at = Int64(k) * 33_333_333
            let line = reader.read(pixels, captureNs: at, nowNs: at, status: [:])
            if let why = errorIn(line) { tell(why); exit(1) }
            k += 1
            if let p = reader.lastPoints { points.append(p.map(Double.init)) }
            if ProcessInfo.processInfo.environment["HEADSHOT_VISION_DEBUG"] != nil, i % 15 == 0, let f = reader.lastFace {
                print(String(format: "  frame %d: box %.0f %.0f %.0f %.0f vision %.1f %.1f %.1f", k, f.rect.0, f.rect.1, f.rect.2, f.rect.3, f.angles.0 * 57.3, f.angles.1 * 57.3, f.angles.2 * 57.3))
            }
            vision.append(reader.visionMs)
            whole.append(reader.frameMs)
            guard let m = (try? JSONSerialization.jsonObject(with: line.data(using: .utf8)!)) as? [String: Any], let status = m["status"] as? [String: Any] else { continue }
            reads[(status["read"] as? String) ?? "none", default: 0] += 1
            if let raw = status["raw"] as? [Double] { raws.append(raw) }
            if ProcessInfo.processInfo.environment["HEADSHOT_VISION_DEBUG"] != nil, let raw = status["raw"] as? [Double] {
                print(String(format: "    raw yaw %.1f pitch %.1f roll %.1f x %.1f z %.1f  fit %.2f px", raw[0], raw[1], raw[2], raw[3], raw[5], (status["fit_px"] as? Double) ?? -1))
            }
            if let p = m["pose"] as? [String: Any], let v = ["yaw", "pitch", "roll", "x", "y", "z"].map({ p[$0] as? Double }) as? [Double] { outs.append(v) }
        }
        (roll, dx, scale) = (step.roll, step.dx, step.scale)
        // The settled third of the step: where it ended, and how much it wandered there.
        let settle = { (v: [[Double]]) -> String in
            let tail = Array(v.suffix(max(1, v.count / 3)))
            guard !tail.isEmpty else { return "none" }
            let names = ["yaw", "pitch", "roll", "x", "y", "z"]
            return (0..<6).map { a in
                let xs = tail.map { $0[a] }
                let mean = xs.reduce(0, +) / Double(xs.count)
                let sd = (xs.map { ($0 - mean) * ($0 - mean) }.reduce(0, +) / Double(xs.count)).squareRoot()
                return String(format: "%@ %.2f±%.2f", names[a], mean, sd)
            }.joined(separator: "  ")
        }
        print("\(step.name): read \(reads)")
        print("  raw  \(settle(raws))")
        print("  out  \(settle(outs))")
        // How much the landmarks wander over the settled third, pixels (the mean of each coordinate's deviation).
        let tail = Array(points.suffix(max(1, points.count / 3))).filter { $0.count == points.last?.count }
        if let n = tail.first?.count, n > 0 {
            let sds = (0..<n).compactMap { a -> Double? in
                let xs = tail.map { $0[a] }
                guard xs.allSatisfy(\.isFinite) else { return nil }
                let mean = xs.reduce(0, +) / Double(xs.count)
                return (xs.map { ($0 - mean) * ($0 - mean) }.reduce(0, +) / Double(xs.count)).squareRoot()
            }
            print(String(format: "  landmark sd px, mean of %d coordinates: %.2f", sds.count, sds.reduce(0, +) / Double(max(1, sds.count))))
        }
    }
    let sorted = { (v: [Double]) in v.sorted() }
    let (vs, ws) = (sorted(vision), sorted(whole))
    print(String(format: "per frame (%d frames, 1280x720): Vision %.1f ms median, %.1f p95; with the pipeline %.1f ms median, %.1f p95", vs.count, vs[vs.count / 2], vs[vs.count * 95 / 100], ws[ws.count / 2], ws[ws.count * 95 / 100]))
}

/// A grey picture as a camera frame.
func frame(_ grey: [UInt8], w: Int, h: Int) -> CVPixelBuffer? {
    var pixels: CVPixelBuffer?
    CVPixelBufferCreate(nil, w, h, kCVPixelFormatType_OneComponent8, nil, &pixels)
    guard let pixels else { return nil }
    CVPixelBufferLockBaseAddress(pixels, [])
    let row = CVPixelBufferGetBytesPerRow(pixels)
    let base = CVPixelBufferGetBaseAddress(pixels)!.assumingMemoryBound(to: UInt8.self)
    grey.withUnsafeBufferPointer { g in for y in 0..<h { memcpy(base + y * row, g.baseAddress! + y * w, w) } }
    CVPixelBufferUnlockBaseAddress(pixels, [])
    return pixels
}

/// Every landmark Vision gives on the face mesh drawn looking straight at the camera, by region, in the mesh's frame
/// (millimetres, x its left, y up, z toward the camera, the nose's tip, noseCrest's fourth point, at the origin), as
/// JSON: each is where the drawn surface lies under the point, so the model is the face Vision's points are on.
/// crates/headshot-ffi/src/pnp.rs's MODEL is made from it (made symmetric, as said there).
func faceModel(_ path: String) {
    guard let mesh = loadMesh(path) else { tell("could not read \(path)"); exit(1) }
    let (w, h, fov) = (1280, 720, 56.0)
    let t = SIMD3(0.0, 0.0, 650.0)
    let (fx, fy) = focal(w: w, h: h, fovDeg: fov)
    let shot = render(mesh, w: w, h: h, fovDeg: fov, rotation: rotationFor(yaw: 0, pitch: 0, roll: 0), t: t)
    let reader = Reader()
    guard let pixels = frame(shot.grey, w: w, h: h) else { exit(1) }
    if let why = errorIn(reader.read(pixels, captureNs: 0, nowNs: 0, status: [:])) { tell(why); exit(1) }
    guard let seen = reader.lastSeen, let crest = seen.regions["noseCrest"], crest.count > 3 else { tell("Vision found no landmarks on the mesh"); exit(1) }
    // A point in the picture to the mesh's frame, at the nearest surface drawn within a few pixels (a point on the face's
    // outline may fall just off it).
    let place = { (q: [Double]) -> SIMD3<Double> in
        let (u, v) = (q[0], q[1])
        var z = Double.infinity
        for dy in -4...4 { for dx in -4...4 {
            let (x, y) = (Int(u) + dx, Int(v) + dy)
            if x >= 0, x < w, y >= 0, y < h, dx * dx + dy * dy <= 16 { z = min(z, shot.depth[y * w + x]) }
        } }
        let cam = SIMD3((u - Double(w) / 2) * z / fx, (v - Double(h) / 2) * z / fy, z)
        return SIMD3(cam.x - t.x, -(cam.y - t.y), -(cam.z - t.z))
    }
    let nose = place(crest[3])
    var all: [String: [[Double]]] = [:]
    for (name, pts) in seen.regions {
        all[name] = pts.map { q in
            let m = place(q) - nose
            return [m.x, m.y, m.z]
        }
    }
    print(String(data: try! JSONSerialization.data(withJSONObject: all, options: .sortedKeys), encoding: .utf8)!)
}

/// The face mesh drawn turned and moved by known amounts, read as camera frames at 30 a second: what the raw fit and the
/// pipeline make of each pose held, against the truth, and what Vision's own angles say.
func benchFace(_ path: String) {
    guard let mesh = loadMesh(path) else { tell("could not read \(path)"); exit(1) }
    // (The field of view the pipeline starts at.)
    let (w, h, fov) = (1280, 720, 72.0)
    let reader = Reader()
    // Each step goes to its pose over 10 frames and holds it for 30. Truth: yaw, pitch, roll (degrees), x, y, z (mm).
    let steps: [(String, [Double])] = [
        ("ahead", [0, 0, 0, 0, 0, 650]), ("ahead", [0, 0, 0, 0, 0, 650]), ("ahead", [0, 0, 0, 0, 0, 650]),
        ("yaw +20 (turned to its right)", [20, 0, 0, 0, 0, 650]), ("yaw -20", [-20, 0, 0, 0, 0, 650]), ("yaw +35", [35, 0, 0, 0, 0, 650]), ("ahead", [0, 0, 0, 0, 0, 650]),
        ("pitch +15 (up)", [0, 15, 0, 0, 0, 650]), ("pitch -15", [0, -15, 0, 0, 0, 650]), ("ahead", [0, 0, 0, 0, 0, 650]),
        ("roll +15 (top to its left)", [0, 0, 15, 0, 0, 650]), ("roll -15", [0, 0, -15, 0, 0, 650]), ("ahead", [0, 0, 0, 0, 0, 650]),
        ("x +50 mm (to its left)", [0, 0, 0, 50, 0, 650]), ("nearer 100 mm", [0, 0, 0, 0, 0, 550]), ("yaw +15 pitch +10", [15, 10, 0, 0, 0, 600]),
    ]
    var was = steps[0].1
    var k = 0
    // Every frame's truth and output, for the still head's steps and the turns' lag.
    var truths: [[Double]] = [], outsAll: [[Double]?] = []
    var rng = SystemRandomNumberGenerator()
    var costs: [Double] = []
    print("step: truth | raw fit mean±sd | out mean±sd (centred, against the first ahead) | Vision's angles (its own signs) | read")
    for (name, to) in steps {
        var raws: [[Double]] = [], outs: [[Double]] = [], visions: [[Double]] = [], reads: [String: Int] = [:]
        for i in 0..<40 {
            let s = min(1, Double(i) / 10)
            let pose = (0..<6).map { was[$0] + (to[$0] - was[$0]) * s }
            // The mesh's origin is not its head's centre: it is turned about the origin, which is near enough for a bench.
            let r = rotationFor(yaw: pose[0], pitch: pose[1], roll: pose[2])
            var shot = render(mesh, w: w, h: h, fovDeg: fov, rotation: r, t: SIMD3(pose[3], -pose[4], pose[5]))
            for j in 0..<shot.grey.count { shot.grey[j] = UInt8(clamping: Int(shot.grey[j]) + Int.random(in: -2...2, using: &rng)) }
            guard let pixels = frame(shot.grey, w: w, h: h) else { continue }
            let at = Int64(k) * 33_333_333
            k += 1
            let line = reader.read(pixels, captureNs: at, nowNs: at, status: [:])
            if let why = errorIn(line) { tell(why); exit(1) }
            costs.append(reader.frameMs)
            truths.append(pose)
            let mm = (try? JSONSerialization.jsonObject(with: line.data(using: .utf8)!)) as? [String: Any]
            outsAll.append((mm?["pose"] as? [String: Any]).flatMap { p in ["yaw", "pitch", "roll"].map { p[$0] as? Double } as? [Double] })
            guard i >= 20, let m = (try? JSONSerialization.jsonObject(with: line.data(using: .utf8)!)) as? [String: Any], let status = m["status"] as? [String: Any] else { continue }
            reads[(status["read"] as? String) ?? "none", default: 0] += 1
            if let raw = status["raw"] as? [Double] { raws.append(raw) }
            if let p = m["pose"] as? [String: Any], let v = ["yaw", "pitch", "roll", "x", "y", "z"].map({ p[$0] as? Double }) as? [Double] { outs.append(v) }
            if let f = reader.lastFace { visions.append([Double(f.angles.0), Double(f.angles.1), Double(f.angles.2)].map { $0 * 180 / .pi }) }
        }
        was = to
        let fmt = { (v: [[Double]], n: Int) -> String in
            guard !v.isEmpty else { return "none" }
            return (0..<n).map { a in
                let xs = v.map { $0[a] }
                let mean = xs.reduce(0, +) / Double(xs.count)
                let sd = (xs.map { ($0 - mean) * ($0 - mean) }.reduce(0, +) / Double(xs.count)).squareRoot()
                return String(format: "%.1f±%.2f", mean, sd)
            }.joined(separator: " ")
        }
        print("\(name): \(to.map { String(format: "%.0f", $0) }.joined(separator: " "))")
        print("    raw  \(fmt(raws, 6))")
        print("    out  \(fmt(outs, 6))")
        print("    vision \(fmt(visions, 3))  read \(reads)")
    }
    let sorted = costs.sorted()
    print(String(format: "per frame, Vision and the pipeline (1280x720): %.1f ms median, %.1f p95", sorted[sorted.count / 2], sorted[sorted.count * 95 / 100]))
    // A still head: the output's change from frame to frame, degrees, over the second half of each step (a step's own settling
    // done) after the first, by which the centre is taken.
    var still = [[Double]](repeating: [], count: 3)
    for i in 41..<truths.count where truths[i] == truths[i - 1] && i % 40 >= 20 {
        guard let a = outsAll[i], let b = outsAll[i - 1] else { continue }
        for j in 0..<3 { still[j].append(abs(a[j] - b[j])) }
    }
    print("still head, the output's change a frame (mean, degrees): " + zip(["yaw", "pitch", "roll"], still).map { String(format: "%@ %.4f", $0, $1.reduce(0, +) / Double(max(1, $1.count))) }.joined(separator: "  ") + " over \(still[0].count) frames")
    // Each turn: how long after the truth passed half way the output did, ms (30 frames a second).
    for (s, (name, to)) in steps.enumerated() where s > 0 {
        let from = steps[s - 1].1
        guard let j = (0..<3).max(by: { abs(to[$0] - from[$0]) < abs(to[$1] - from[$1]) }), abs(to[j] - from[j]) >= 10 else { continue }
        let base = s * 40, half = (from[j] + to[j]) / 2, up = to[j] > from[j]
        let crossed = { (v: Double) in up ? v >= half : v <= half }
        let truthAt = (base..<(base + 40)).first { crossed(truths[$0][j]) }
        // (The output is centred on the first frames ahead, where the truth is 0.)
        let outAt = (base..<(base + 40)).first { outsAll[$0].map { crossed($0[j]) } ?? false }
        if let t = truthAt, let o = outAt {
            print(String(format: "%@: the output passed half way %.0f ms after the truth", name, Double(o - t) * 1000 / 30))
        } else {
            print("\(name): the output never passed half way")
        }
    }
}

// MARK: - Main

let args = Array(CommandLine.arguments.dropFirst())
if args.first == "cameras" {
    let data = try! JSONSerialization.data(withJSONObject: cameraList())
    print(String(data: data, encoding: .utf8)!)
    exit(0)
}
if args.first == "bench" {
    guard args.count == 2 else {
        tell("headshot-vision bench <picture with a face>")
        exit(2)
    }
    bench(args[1])
    exit(0)
}
if args.first == "face-model" || args.first == "bench-face" {
    guard args.count == 2 else {
        tell("headshot-vision \(args[0]) <ICT-FaceKit's generic_neutral_mesh.obj>")
        exit(2)
    }
    if args[0] == "face-model" { faceModel(args[1]) } else { benchFace(args[1]) }
    exit(0)
}

if args.first == "replay" {
    guard args.count == 2 else {
        tell("headshot-vision replay <recording>")
        exit(2)
    }
    replay(args[1])
    exit(0)
}

let tracker = Tracker()
// A capture leaves the tilt unmeasured, as `replay` does, so that a replay reads as its capture did.
let tiltOn: Result<Bool, TiltError> = args.first == "capture" ? .success(false) : cameraTiltOn()
switch tiltOn {
case .success(true):
    let folder = Bundle.main.executableURL!.resolvingSymlinksInPath().deletingLastPathComponent().appendingPathComponent("geocalib")
    tracker.reader.tilt = Tilt(pipeline: tracker.reader.pipeline, folder: folder)
case .success(false):
    break
case .failure(let error):
    tell(error.message)
    say(["type": "error", "message": error.message])
    exit(1)
}
// headshot-vision capture <dir> [seconds]: the default camera through the pipeline as the tracker reads it, recorded for
// `replay` (the frames' lines on standard output as ever, and with HEADSHOT_VISION_TRACE a trace of each on standard
// error).
if args.first == "capture" {
    let given = args.count > 2 ? Double(args[2]) : 45
    guard args.count >= 2, let seconds = given, seconds > 0 else {
        tell("headshot-vision capture <directory> [seconds]")
        exit(2)
    }
    let recorder: Recorder
    do {
        recorder = try Recorder(args[1], seconds: seconds, ends: true)
    } catch {
        tell("recording into \(args[1]): \(error.localizedDescription)")
        exit(1)
    }
    tracker.reader.recorder = recorder
    queue.async { tracker.start(nil) }
} else {
    // HEADSHOT_VISION_RECORD=<dir> (and HEADSHOT_VISION_RECORD_S, 50 by default): the camera recorded for `replay` as
    // the tracker reads it in an app, from its first frame, for an app that may use the camera where a terminal may not.
    // Each started camera's recording is a folder of its own in that one, named for when it began and the program, as an
    // app may run the program more than once at a time (to ask for its cameras, say), and no run's files are another's.
    let env = ProcessInfo.processInfo.environment
    if let dir = env["HEADSHOT_VISION_RECORD"], !dir.isEmpty {
        tracker.recordTo = (dir, env["HEADSHOT_VISION_RECORD_S"].flatMap(Double.init) ?? 50)
    }
    queue.async { say(["type": "ready", "version": "vision-2", "smooths": true]) }
}

let watchdog = DispatchSource.makeTimerSource(queue: queue)
watchdog.schedule(deadline: .now() + 1, repeating: 1)
watchdog.setEventHandler { tracker.watch() }
watchdog.resume()

// Commands, a line of JSON each, read on a thread of their own. When the input closes (the app that started this is
// gone) the camera is let go and the program ends.
Thread.detachNewThread {
    while let line = readLine() {
        guard let data = line.data(using: .utf8), let m = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] else {
            queue.async { say(["type": "error", "message": "a line that is no command: \(line.prefix(80))"]) }
            continue
        }
        queue.async { tracker.take(m, line: line) }
    }
    // (A capture ends at its own time, input or none.)
    if args.first == "capture" { return }
    if opening.withLock({ $0 }) { exit(0) }
    queue.async { tracker.finish() }
}

dispatchMain()
