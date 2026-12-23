// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// A face mesh drawn at a known pose, for the bench (main.swift, `bench-face` and `face-model`):
// a plain software rasterizer, lit from the camera, into a grey picture and its depth. The mesh is
// an OBJ in centimetres looking along +z, +y up, +x its own left: ICT-FaceKit's
// generic_neutral_mesh.obj (MIT), which is not in this repository.

import Foundation

struct Mesh {
    /** Vertices in millimetres, in the model's frame (x the face's left, y up, z toward the camera when it faces it). */
    var vertices: [SIMD3<Double>] = []
    var triangles: [(Int, Int, Int)] = []
}

func loadMesh(_ path: String) -> Mesh? {
    guard let text = try? String(contentsOfFile: path, encoding: .utf8) else { return nil }
    var mesh = Mesh()
    for line in text.split(separator: "\n") {
        if line.hasPrefix("v ") {
            let v = line.split(separator: " ").dropFirst().prefix(3).compactMap { Double($0) }
            if v.count == 3 { mesh.vertices.append(SIMD3(v[0], v[1], v[2]) * 10) }
        } else if line.hasPrefix("f ") {
            let idx = line.split(separator: " ").dropFirst().compactMap { Int($0.split(separator: "/").first ?? "") }.map { $0 - 1 }
            if idx.count >= 3 { for k in 1..<(idx.count - 1) { mesh.triangles.append((idx[0], idx[k], idx[k + 1])) } }
        }
    }
    return mesh
}

/// OpenTrack's angles, degrees, as the turn of the model in the camera's frame (x right, y down, z into the scene):
/// FRONT * Ry(-yaw) Rx(-pitch) Rz(-roll), as crates/headshot-ffi/src/pnp.rs has it (rotation_for).
func rotationFor(yaw: Double, pitch: Double, roll: Double) -> [[Double]] {
    let (a, b, c) = (-yaw * .pi / 180, -pitch * .pi / 180, -roll * .pi / 180)
    let ry = [[cos(a), 0, sin(a)], [0, 1, 0], [-sin(a), 0, cos(a)]]
    let rx = [[1, 0, 0], [0, cos(b), -sin(b)], [0, sin(b), cos(b)]]
    let rz = [[cos(c), -sin(c), 0], [sin(c), cos(c), 0], [0, 0, 1]]
    let mul = { (p: [[Double]], q: [[Double]]) in (0..<3).map { i in (0..<3).map { j in (0..<3).map { p[i][$0] * q[$0][j] }.reduce(0, +) } } }
    return mul([[1, 0, 0], [0, -1, 0], [0, 0, -1]], mul(ry, mul(rx, rz)))
}

/// The camera's focal lengths for a `w` by `h` picture at a diagonal field of view, as the core's tracker has them.
func focal(w: Int, h: Int, fovDeg: Double) -> (Double, Double) {
    let (wf, hf) = (Double(w), Double(h))
    let diag = fovDeg * .pi / 180
    let fovW = 2 * atan(tan(diag / 2) / (1 + (hf / wf) * (hf / wf)).squareRoot())
    let fovH = 2 * atan(tan(diag / 2) / (1 + (wf / hf) * (wf / hf)).squareRoot())
    return (0.5 * wf / tan(0.5 * fovW), 0.5 * hf / tan(0.5 * fovH))
}

/// The mesh drawn turned by `rotation` with its origin at `t` (millimetres, the camera's frame): its grey picture, and
/// the depth of what is drawn at each pixel (infinity where nothing is).
func render(_ mesh: Mesh, w: Int, h: Int, fovDeg: Double, rotation r: [[Double]], t: SIMD3<Double>) -> (grey: [UInt8], depth: [Double]) {
    let (fx, fy) = focal(w: w, h: h, fovDeg: fovDeg)
    let (cx, cy) = (Double(w) / 2, Double(h) / 2)
    let cam = mesh.vertices.map { v in SIMD3(r[0][0] * v.x + r[0][1] * v.y + r[0][2] * v.z, r[1][0] * v.x + r[1][1] * v.y + r[1][2] * v.z, r[2][0] * v.x + r[2][1] * v.y + r[2][2] * v.z) + t }
    let screen = cam.map { SIMD2(fx * $0.x / $0.z + cx, fy * $0.y / $0.z + cy) }
    var depth = [Double](repeating: .infinity, count: w * h)
    var grey = [UInt8](repeating: 110, count: w * h)
    // Lit from a little above the camera.
    let light = simd_normalize3(SIMD3(0.2, -0.5, -1.0))
    for (i, j, k) in mesh.triangles {
        let (a, b, c) = (cam[i], cam[j], cam[k])
        guard a.z > 1, b.z > 1, c.z > 1 else { continue }
        let n = simd_normalize3(cross3(b - a, c - a))
        let centre = (a + b + c) / 3
        // (Only the side that faces the camera.)
        guard dot3(n, centre) < 0 else { continue }
        let shade = max(0, dot3(n, light))
        let value = UInt8(clamping: Int(30 + 210 * shade))
        let (p, q, s) = (screen[i], screen[j], screen[k])
        let area = (q.x - p.x) * (s.y - p.y) - (q.y - p.y) * (s.x - p.x)
        guard abs(area) > 1e-9 else { continue }
        let x0 = max(0, Int(min(p.x, q.x, s.x).rounded(.down))), x1 = min(w - 1, Int(max(p.x, q.x, s.x).rounded(.up)))
        let y0 = max(0, Int(min(p.y, q.y, s.y).rounded(.down))), y1 = min(h - 1, Int(max(p.y, q.y, s.y).rounded(.up)))
        guard x0 <= x1, y0 <= y1 else { continue }
        for y in y0...y1 {
            for x in x0...x1 {
                let (px, py) = (Double(x) + 0.5, Double(y) + 0.5)
                let w0 = ((q.x - px) * (s.y - py) - (q.y - py) * (s.x - px)) / area
                let w1 = ((s.x - px) * (p.y - py) - (s.y - py) * (p.x - px)) / area
                let w2 = 1 - w0 - w1
                guard w0 >= 0, w1 >= 0, w2 >= 0 else { continue }
                let z = 1 / (w0 / a.z + w1 / b.z + w2 / c.z)
                let at = y * w + x
                if z < depth[at] {
                    depth[at] = z
                    grey[at] = value
                }
            }
        }
    }
    return (grey, depth)
}

func dot3(_ a: SIMD3<Double>, _ b: SIMD3<Double>) -> Double { a.x * b.x + a.y * b.y + a.z * b.z }
func cross3(_ a: SIMD3<Double>, _ b: SIMD3<Double>) -> SIMD3<Double> { SIMD3(a.y * b.z - a.z * b.y, a.z * b.x - a.x * b.z, a.x * b.y - a.y * b.x) }
func simd_normalize3(_ a: SIMD3<Double>) -> SIMD3<Double> { a / dot3(a, a).squareRoot() }
