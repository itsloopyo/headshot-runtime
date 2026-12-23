// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! Poses from an OpenTrack sender on UDP, as cameraunlock-core's mods read them: six little-endian
//! doubles (x, y, z in centimetres, yaw, pitch, roll in degrees, OpenTrack's axes, which are the
//! session's); anything after them is not read. Never recentred here: the sender owns its centre,
//! and its poses are taken as it sends them. Eased as core eases them: frame interpolation alone
//! for a sender on this machine, core's remote smoothing for one on the network. Never through the
//! webcam's filters.

use std::net::SocketAddr;

use headshot::pose::Pose;
use headshot::quat::{self, from_euler_yxz};

pub const DEFAULT_PORT: u16 = 4242;
/// With no packet for this long the sender has stopped, and the webcam is used again.
pub const SILENT_NS: i64 = 1_000_000_000;

const MIN_PACKET: usize = 48;
const MAX_ROTATION_DEG: f64 = 360.0;
const MAX_POSITION_CM: f64 = 10_000.0;

/// cameraunlock-core's smoothing (math/smoothing_utils.h): 0 for a sender on this machine, 0.15 for
/// one on the network, as speeds of exponential easing between 50 (smoothing 0) and 0.1 (smoothing 1).
const LOCAL_SMOOTHING: f64 = 0.0;
const REMOTE_SMOOTHING: f64 = 0.15;
const FRAME_INTERPOLATION_SPEED: f64 = 50.0;
const MAX_SMOOTHING_SPEED: f64 = 0.1;

/// A packet's pose, or None for one that is too short or carries a number no pose has (core's bounds:
/// a datagram from anyone on the network must not put the view out of reach).
pub fn parse(packet: &[u8]) -> Option<[f64; 6]> {
    if packet.len() < MIN_PACKET {
        return None;
    }
    let mut pose = [0.0; 6];
    for (i, v) in pose.iter_mut().enumerate() {
        *v = f64::from_le_bytes(packet[i * 8..i * 8 + 8].try_into().expect("eight bytes"));
    }
    let (position, rotation) = pose.split_at(3);
    if !position.iter().all(|v| v.is_finite() && v.abs() <= MAX_POSITION_CM) || !rotation.iter().all(|v| v.is_finite() && v.abs() <= MAX_ROTATION_DEG) {
        return None;
    }
    Some(pose)
}

/// Whether a sender is on another machine. Loopback is all of 127.0.0.0/8 (and ::1, and IPv4's
/// loopback mapped into IPv6), as core's IsRemoteAddress has it.
pub fn is_remote(from: &SocketAddr) -> bool {
    match from {
        SocketAddr::V4(a) => !a.ip().is_loopback(),
        SocketAddr::V6(a) => !(a.ip().is_loopback() || a.ip().to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())),
    }
}

/// Core's CalculateSmoothingFactor: how far toward the target to move after `dt_s` seconds.
fn ease(smoothing: f64, dt_s: f64) -> f64 {
    let speed = (FRAME_INTERPOLATION_SPEED - (FRAME_INTERPOLATION_SPEED - MAX_SMOOTHING_SPEED) * smoothing).clamp(MAX_SMOOTHING_SPEED, FRAME_INTERPOLATION_SPEED);
    1.0 - (-speed * dt_s).exp()
}

fn pose_of(v: &[f64; 6], at_ns: i64) -> Pose {
    // (Angles as the quaternion gives them, so a pose drawn and a pose polled read alike: a sender's yaw of 200 is -160.)
    Pose { x: v[0], y: v[1], z: v[2], yaw: v[3], pitch: v[4], roll: v[5], quat: from_euler_yxz(v[3], v[4], v[5]), capture_ns: at_ns }.with_euler_from_quat()
}

/// The sender's poses as the game draws them.
#[derive(Default)]
pub struct Follow {
    /// The last packet's pose, when it came, and whether its sender is on the network.
    latest: Option<(Pose, bool)>,
    /// The pose last drawn and when, eased toward the latest.
    shown: Option<(Pose, i64)>,
}

impl Follow {
    pub fn take(&mut self, pose: &[f64; 6], remote: bool, now_ns: i64) {
        self.latest = Some((pose_of(pose, now_ns), remote));
    }

    /// Whether a packet came within SILENT_NS of `now_ns`.
    pub fn fresh(&self, now_ns: i64) -> bool {
        self.latest.is_some_and(|(pose, _)| now_ns - pose.capture_ns <= SILENT_NS)
    }

    /// Whether the sender is on another machine; None before a packet.
    pub fn remote(&self) -> Option<bool> {
        self.latest.map(|(_, remote)| remote)
    }

    /// The last pose, unsmoothed, as the sender sent it.
    pub fn latest(&self) -> Option<Pose> {
        self.latest.map(|(pose, _)| pose)
    }

    /// The pose to draw at `now_ns`, eased from the last drawn.
    pub fn at(&mut self, now_ns: i64) -> Option<Pose> {
        let (target, remote) = self.latest?;
        let drawn = match self.shown {
            None => target,
            Some((shown, shown_ns)) => {
                let t = ease(if remote { REMOTE_SMOOTHING } else { LOCAL_SMOOTHING }, (now_ns - shown_ns).max(0) as f64 / 1e9);
                let lerp = |a: f64, b: f64| a + (b - a) * t;
                Pose {
                    x: lerp(shown.x, target.x),
                    y: lerp(shown.y, target.y),
                    z: lerp(shown.z, target.z),
                    quat: quat::slerp(shown.quat, target.quat, t as f32),
                    capture_ns: target.capture_ns,
                    ..shown
                }
                .with_euler_from_quat()
            }
        };
        self.shown = Some((drawn, now_ns));
        Some(drawn)
    }

    /// Forgets the sender.
    pub fn reset(&mut self) {
        *self = Follow::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(v: [f64; 6], trailer: Option<u8>) -> Vec<u8> {
        let mut out: Vec<u8> = v.iter().flat_map(|x| x.to_le_bytes()).collect();
        if let Some(counter) = trailer {
            out.extend_from_slice(b"HCAM");
            out.extend_from_slice(&[1, counter]);
        }
        out
    }

    #[test]
    fn a_packet_is_six_doubles_in_bounds() {
        assert_eq!(parse(&packet([1.0, 2.0, 3.0, 10.0, -20.0, 5.0], None)).unwrap(), [1.0, 2.0, 3.0, 10.0, -20.0, 5.0]);
        assert_eq!(parse(&packet([1.0, 2.0, 3.0, 10.0, -20.0, 5.0], Some(7))).unwrap(), [1.0, 2.0, 3.0, 10.0, -20.0, 5.0], "a trailer is not read");
        assert!(parse(&packet([0.0; 6], None)[..47]).is_none(), "short");
        assert!(parse(&packet([0.0, 0.0, 0.0, 361.0, 0.0, 0.0], None)).is_none(), "past a full turn");
        assert!(parse(&packet([10_001.0, 0.0, 0.0, 0.0, 0.0, 0.0], None)).is_none(), "past 100 m");
        assert!(parse(&packet([0.0, f64::NAN, 0.0, 0.0, 0.0, 0.0], None)).is_none(), "not a number");
    }

    #[test]
    fn loopback_is_the_whole_block_and_ipv6_loopback() {
        for local in ["127.0.0.1:1", "127.0.0.2:1", "[::1]:1", "[::ffff:127.0.0.1]:1"] {
            assert!(!is_remote(&local.parse().unwrap()), "{local}");
        }
        for remote in ["192.168.1.20:1", "10.0.0.5:1", "[fe80::1]:1"] {
            assert!(is_remote(&remote.parse().unwrap()), "{remote}");
        }
    }

    #[test]
    fn poses_are_taken_as_sent_and_a_headcam_trailer_recentres_nothing() {
        let mut f = Follow::default();
        f.take(&parse(&packet([1.0, 2.0, 3.0, 30.0, 10.0, -5.0], Some(4))).unwrap(), true, 0);
        let p = f.at(0).unwrap();
        assert!((p.x - 1.0).abs() < 1e-9 && (p.yaw - 30.0).abs() < 1e-3 && (p.pitch - 10.0).abs() < 1e-3 && (p.roll + 5.0).abs() < 1e-3, "{p:?}");
        f.take(&parse(&packet([1.0, 2.0, 3.0, 30.0, 10.0, -5.0], Some(5))).unwrap(), true, 1);
        assert!((f.latest().unwrap().yaw - 30.0).abs() < 1e-3, "a new recenter counter changes nothing");
    }

    #[test]
    fn a_pose_polled_and_drawn_give_the_same_angles() {
        let mut f = Follow::default();
        f.take(&parse(&packet([0.0, 0.0, 0.0, 200.0, 0.0, 0.0], None)).unwrap(), false, 0);
        assert!((f.latest().unwrap().yaw + 160.0).abs() < 1e-3, "{:?}", f.latest());
        assert!((f.at(0).unwrap().yaw + 160.0).abs() < 1e-3);
        assert!((f.at(16_000_000).unwrap().yaw + 160.0).abs() < 1e-3);
    }

    #[test]
    fn a_remote_sender_is_eased_more_than_a_local_one() {
        let step = |remote: bool| {
            let mut f = Follow::default();
            f.take(&parse(&packet([0.0; 6], None)).unwrap(), remote, 0);
            f.at(0);
            f.take(&parse(&packet([0.0, 0.0, 0.0, 10.0, 0.0, 0.0], None)).unwrap(), remote, 16_000_000);
            f.at(16_000_000).unwrap().yaw
        };
        // Core's factors after 16 ms: 1 - e^(-50 * 0.016) and 1 - e^(-42.5 * 0.016) of the way.
        assert!((step(false) - 10.0 * (1.0 - (-0.8f64).exp())).abs() < 0.01, "{}", step(false));
        assert!((step(true) - 10.0 * (1.0 - (-0.68f64).exp())).abs() < 0.01, "{}", step(true));
    }

    #[test]
    fn a_sender_is_fresh_for_a_second() {
        let mut f = Follow::default();
        assert!(!f.fresh(0));
        f.take(&parse(&packet([0.0; 6], None)).unwrap(), false, 5);
        assert!(f.fresh(5 + SILENT_NS) && !f.fresh(6 + SILENT_NS));
    }
}
