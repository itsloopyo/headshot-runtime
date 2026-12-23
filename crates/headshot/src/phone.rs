// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! The centre for a phone stood before the player, tracking with its front camera
//! ([`crate::tracker`]) and knowing how it is held from its rotation sensor.
//!
//! The sensor (Android's rotation vector: the phone's frame to a world whose Z is up) puts the
//! camera in a world frame whose Y axis is the true vertical, and the tracker's pose is carried
//! into it. [`Guided`] centres it there, as it does ARKit's, so that a turn about the vertical
//! is yaw however the phone or the head was tipped at the centre (the level frame of
//! [`crate::calibration::Centre::levelled`], which the webcam reads leans in but not turns), the phone turned or tipped after the centre does
//! not move the pose, and leans are read level.
//!
//! The phone's place given to [`Guided`] for its device-moved recenter has the heading left
//! out, so only tipping the phone (back, forward or in the screen's plane) asks for a recenter:
//! Android documents the game rotation vector's heading as free to drift, where its tilt is held
//! to gravity. A gyro-fused sensor's heading does carry the frames, so a turn of the phone is
//! taken out of the pose, and so is any drift of that heading. The phone's rule for when its
//! moves ask ([`crate::guided::PHONE_TRIGGER`]) is the one Headcam has always used: tipped 5
//! degrees for 1.5 s, or swung 15 degrees. A sensor with no gyro (a geomagnetic rotation vector)
//! is too noisy to carry the pose by on every frame: its reading, heading left out, places the camera only while a centre
//! is waited on and taken, and the camera stays there until the next. Tipping such a phone asks
//! for a recenter as for any, and that recenter levels the pose by where the phone now is.
//!
//! Each frame is carried by the display rotation it was captured at, given with it
//! ([`Phone::step_at`]), as the camera's frames are turned upright by it.
//!
//! Times are the tracked frames' capture times: a recenter asked for is handed to [`Guided`] at
//! the next tracked frame, stamped with its time, so the request and the frames are on one
//! clock whatever clock the camera keeps.

use crate::guided::{Device, Guided, Reason, Taken, PHONE_TRIGGER};
use crate::output::{EYE_FORWARD_CM, EYE_UP_CM};
use crate::pose::Pose;
use crate::quat::Quat;

/// A quarter turn about x, from Android's world (Z up) to the world the head is centred in, on
/// the tracker's rotation axes: x the phone's right, y down and z away from the player for an
/// upright phone, so an upright phone's camera is that world with no turn.
fn android_to_world() -> Quat {
    Quat::from_axis_angle(std::f32::consts::FRAC_PI_2, 1.0, 0.0, 0.0)
}

/// The tracker's rotation axes in the phone's frame (Android's: x right, y up, z out of the
/// screen), on the camera's frames turned upright: x, -y, -z, half a turn about x.
fn rotation_axes() -> Quat {
    Quat::new(0.0, 1.0, 0.0, 0.0)
}

fn assert_display_rotation(deg: i32) {
    assert!([0, 90, 180, 270].contains(&deg), "a display rotation of {deg} degrees: 0, 90, 180 or 270");
}

fn turned(q: Quat, v: [f64; 3]) -> [f64; 3] {
    let m = q.to_rotation_matrix().map(f64::from);
    [0, 1, 2].map(|i| m[i] * v[0] + m[3 + i] * v[1] + m[6 + i] * v[2])
}

/// The heading the camera looks along is read from while the camera's axis is at least 30
/// degrees from straight up or down (this is its horizontal part); nearer, where a little tilt
/// noise would swing the heading far, the last heading read is kept.
const MIN_LEVEL_SIN: f64 = 0.5;

/// The heading of an upright, unturned phone's camera in Android's world: its axis (the
/// phone's z) points along -Y.
const UNTURNED_HEADING: f64 = -std::f64::consts::FRAC_PI_2;

/// The tracker gives position on axes that are its rotation axes mirrored through the origin
/// (tracker.rs: `world_rotation` builds the rotation on the head's unmirrored place (xpos, ypos,
/// ray_z), which `publish`'s (w, z, -y, x) puts at (ray_z, -ypos, xpos) on the rotation axes,
/// and publishes the position (zpos, ypos, -xpos) with zpos = -ray_z). This takes one to the
/// other, either way. A negation commutes with every turn and with Guided's centring, so taken
/// in and out again it changes no output: it keeps the world the head is centred in the one
/// the head is really in, which Guided's device place is given in.
fn swap_position_axes([x, y, z]: [f64; 3]) -> [f64; 3] {
    [-x, -y, -z]
}

pub struct Phone {
    centre: Guided,
    /// The phone in Android's world as the frames are carried by (the display's turn is the
    /// frame's own).
    carried: Quat,
    /// The phone in Android's world as the sensor last placed it, its heading left out if it is
    /// not trusted.
    read: Quat,
    /// The display rotation [`Phone::set_sensor`] was last given, for [`Phone::step`].
    display_rotation_deg: i32,
    /// Whether [`Phone::read`] carries every frame (a gyro-fused sensor), or only those while a
    /// centre is waited on.
    every_frame: bool,
    /// No centre taken since the session started.
    uncentred: bool,
    /// Whether the sensor has given a reading.
    sensed: bool,
    /// The camera's heading in Android's world, radians, as last read.
    heading: f64,
    /// A recenter asked for, handed to [`Guided`] at the next tracked frame.
    asked: Option<Reason>,
}

impl Default for Phone {
    fn default() -> Phone {
        Phone::new()
    }
}

impl Phone {
    /// With no sensor reading the camera is taken as upright and its moves ask for nothing.
    /// [`Phone::session_reset`] starts a session.
    pub fn new() -> Phone {
        let mut centre = Guided::new();
        centre.set_device_trigger(PHONE_TRIGGER);
        // Until a reading, the phone is taken as upright and unturned: a quarter turn about x.
        Phone { centre, carried: android_to_world(), read: android_to_world(), display_rotation_deg: 0, every_frame: true, uncentred: true, sensed: false, heading: UNTURNED_HEADING, asked: None }
    }

    /// The rotation sensor's latest reading: Android's rotation vector `sensor` (as
    /// SensorManager.getQuaternionFromVector gives it: w, x, y, z), the turn the camera's frames
    /// are given to stand upright on the display (`display_rotation_deg`: 0, 90, 180 or 270
    /// degrees, which [`Phone::step`] carries frames by; [`Phone::step_at`] takes each frame's
    /// own), and whether the sensor's heading is trusted (gyro-fused).
    pub fn set_sensor(&mut self, sensor: Quat, display_rotation_deg: i32, heading: bool) {
        assert_display_rotation(display_rotation_deg);
        let sensor = sensor.normalize();
        let axis = turned(sensor, [0.0, 0.0, 1.0]);
        if axis[0].hypot(axis[1]) >= MIN_LEVEL_SIN {
            self.heading = axis[1].atan2(axis[0]);
        }
        let unturned = (Quat::from_axis_angle((UNTURNED_HEADING - self.heading) as f32, 0.0, 0.0, 1.0) * sensor).normalize();
        self.read = if heading { sensor } else { unturned };
        self.display_rotation_deg = display_rotation_deg;
        self.every_frame = heading;
        // A centre taken before the first reading was taken with the camera upright: the next
        // frame is taken again, as the phone is.
        if !self.sensed && !self.uncentred {
            self.centre.take_next_frame();
        }
        self.sensed = true;
        // The phone itself, not its camera's frames, which the display turns: turning the
        // display is not a move of the phone.
        self.centre.set_device(Device { quat: (android_to_world() * unturned).normalize(), position_m: [0.0; 3] });
    }

    /// The camera's rotation from the tracker's rotation axes into the level world, for a frame
    /// turned upright by `display_rotation_deg`.
    fn camera(&self, display_rotation_deg: i32) -> Quat {
        let display = Quat::from_axis_angle(-(display_rotation_deg as f32).to_radians(), 0.0, 0.0, 1.0);
        (android_to_world() * self.carried * display * rotation_axes()).normalize()
    }

    /// The tracker's pose in the level world, on its rotation axes, anchored between the eyes.
    /// (Not by [`Pose::eye_anchored`], which turns the eyes' offset by the rotation and adds it
    /// to the position as it comes, on the other axes: with the phone's own turn in the rotation
    /// the eyes would move when the phone did.)
    fn in_world(&self, raw: &Pose, display_rotation_deg: i32) -> Pose {
        let camera = self.camera(display_rotation_deg);
        let quat = (camera * raw.quat).normalize();
        let head = turned(camera, swap_position_axes([raw.x, raw.y, raw.z]));
        let eyes = turned(quat, swap_position_axes([0.0, EYE_UP_CM, -EYE_FORWARD_CM]));
        Pose { x: head[0] + eyes[0], y: head[1] + eyes[1], z: head[2] + eyes[2], quat, ..*raw }
    }

    /// One tracked frame, the pose as the tracker gives it, timed by its `capture_ns`, carried
    /// by the display rotation [`Phone::set_sensor`] was last given. Returns whether a centre
    /// was taken on it, and the pose relative to the centre, on the tracker's axes.
    pub fn step(&mut self, raw: &Pose) -> (Taken, Pose) {
        self.step_at(raw, self.display_rotation_deg)
    }

    /// As [`Phone::step`], for a frame turned upright by `display_rotation_deg` (0, 90, 180 or
    /// 270), the rotation it was captured at.
    pub fn step_at(&mut self, raw: &Pose, display_rotation_deg: i32) -> (Taken, Pose) {
        assert_display_rotation(display_rotation_deg);
        if let Some(reason) = self.asked.take() {
            self.centre.request(reason, raw.capture_ns);
        }
        if self.every_frame || self.uncentred || self.centre.pending().is_some() {
            self.carried = self.read;
        }
        let world = self.in_world(raw, display_rotation_deg);
        let taken = self.centre.tick(&world, raw.capture_ns);
        if taken != Taken::No {
            self.uncentred = false;
        }
        let out = self.centre.apply(&world);
        let [x, y, z] = swap_position_axes([out.x, out.y, out.z]);
        (taken, Pose { x, y, z, ..out })
    }

    /// Asks for a recenter, in place of any pending, from the next tracked frame.
    pub fn request(&mut self, reason: Reason) {
        self.asked = Some(reason);
    }

    /// The recenter waiting on a still head.
    pub fn pending(&self) -> Option<Reason> {
        self.asked.or(self.centre.pending())
    }

    /// How near the pending recenter is to being taken, as [`Guided::lock_on`] gives it.
    pub fn lock_on(&self) -> f64 {
        if self.asked.is_some() {
            0.0
        } else {
            self.centre.lock_on()
        }
    }

    /// Tracking started: the next tracked frame is the centre, taken without a word, and a
    /// recenter is asked for 1.5 s later. A recenter pending stays.
    pub fn session_reset(&mut self) {
        self.uncentred = true;
        self.centre.session_reset();
    }

    /// Whether a session asks for its own recenter (on unless set off).
    pub fn set_session_start_recenter(&mut self, on: bool) {
        self.centre.set_session_start_recenter(on);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calibration::{Calibration, Tick};
    use crate::guided::Reason;
    use crate::quat::from_euler_yxz;

    fn about(deg: f64, axis: [f32; 3]) -> Quat {
        Quat::from_axis_angle(deg.to_radians() as f32, axis[0], axis[1], axis[2])
    }

    const X: [f32; 3] = [1.0, 0.0, 0.0];
    const Z: [f32; 3] = [0.0, 0.0, 1.0];

    /// A phone turned `heading` about the vertical, tipped `tilt` back from upright and rolled
    /// `roll` on its stand, in Android's world.
    fn phone(heading: f64, tilt: f64, roll: f64) -> Quat {
        about(heading, Z) * about(90.0 - tilt, X) * about(roll, Z)
    }

    /// A head facing an unturned upright phone, level, in Android's world.
    fn level_head() -> Quat {
        about(90.0, X) * rotation_axes()
    }

    /// What the tracker gives for a head at `head` (Android's world) and `at` (centimetres in
    /// Android's world from the camera), seen by a phone at `sensor` with the display turned by
    /// `rotation`: the rotation on its axes, and the position as tracker.rs publishes it, the
    /// head's place on those axes negated (`publish` gives (zpos, ypos, -xpos) where the
    /// rotation puts the head at (ray_z, -ypos, xpos), and `world_rotation` takes ray_z as -zpos).
    fn seen(sensor: Quat, rotation: i32, head: Quat, at: [f64; 3]) -> Pose {
        let device = sensor * Quat::from_axis_angle(-(rotation as f32).to_radians(), 0.0, 0.0, 1.0);
        let axes = device * rotation_axes();
        let quat = (axes.inverse() * head).normalize();
        let [x, y, z] = turned(axes.inverse(), at).map(|v| -v);
        Pose { x, y, z, quat, ..Pose::ZERO }.with_euler_from_quat()
    }

    fn timed(raw: Pose, capture_ns: i64) -> Pose {
        Pose { capture_ns, ..raw }
    }

    fn centred(sensor: Quat, rotation: i32, head: Quat, at: [f64; 3]) -> Phone {
        centred_with(sensor, rotation, true, head, at)
    }

    fn centred_with(sensor: Quat, rotation: i32, heading: bool, head: Quat, at: [f64; 3]) -> Phone {
        let mut p = Phone::new();
        p.set_session_start_recenter(false);
        p.session_reset();
        p.set_sensor(sensor, rotation, heading);
        assert_eq!(p.step(&timed(seen(sensor, rotation, head, at), 0)).0, Taken::Silently);
        p
    }

    fn assert_near(got: f64, want: f64, within: f64, what: &str) {
        assert!((got - want).abs() < within, "{what}: got {got}, want {want}");
    }

    /// The player in front of an unturned phone, 60 cm out along its screen's normal, level.
    fn in_front(sensor: Quat) -> [f64; 3] {
        let n = turned(sensor, [0.0, 0.0, 1.0]);
        let h = (n[0] * n[0] + n[1] * n[1]).sqrt();
        [60.0 * n[0] / h, 60.0 * n[1] / h, 0.0]
    }

    #[test]
    fn a_turn_about_gravity_is_yaw_alone_however_the_phone_and_the_head_were_tipped() {
        for rotation in [0, 90, 180, 270] {
            for (tilt, roll) in [(-30.0, 0.0), (0.0, 0.0), (20.0, 8.0), (35.0, -10.0)] {
                for (pitch, head_roll) in [(-20.0, 0.0), (0.0, 15.0), (20.0, -15.0)] {
                    let sensor = phone(35.0, tilt, roll);
                    let neutral = level_head() * from_euler_yxz(25.0, pitch, head_roll);
                    let mut p = centred(sensor, rotation, neutral, in_front(sensor));
                    for yaw in [-60.0, 30.0, 80.0] {
                        let (_, out) = p.step(&timed(seen(sensor, rotation, about(-yaw, Z) * neutral, in_front(sensor)), 1));
                        let what = format!("display {rotation}, phone {tilt}/{roll}, head {pitch}/{head_roll}, turn {yaw}");
                        assert_near(out.yaw, yaw, 0.02, &format!("{what}: yaw"));
                        assert_near(out.pitch, 0.0, 0.02, &format!("{what}: pitch"));
                        assert_near(out.roll, 0.0, 0.02, &format!("{what}: roll"));
                    }
                }
            }
        }
    }

    #[test]
    fn the_rotation_is_the_webcams_levelled_centre_given_the_sensors_up_for_a_head_level_at_the_centre() {
        // (The webcam reads the turn in the head's own frame at the centre, the phone in that frame
        // levelled: the two are one for a head level there.)
        for (tilt, roll) in [(-30.0, 0.0), (15.0, 8.0), (30.0, -5.0)] {
            let sensor = phone(35.0, tilt, roll);
            let camera = (android_to_world() * sensor * rotation_axes()).normalize();
            let up = turned(camera.inverse(), [0.0, -1.0, 0.0]);
            for heading in [-30.0, 0.0, 25.0] {
                let neutral = level_head() * from_euler_yxz(heading, 0.0, 0.0);
                let mut p = centred(sensor, 0, neutral, in_front(sensor));
                let mut webcam = Calibration::new(None);
                webcam.set_camera_up(Some(up));
                webcam.press(0);
                assert_eq!(webcam.tick(Some(&seen(sensor, 0, neutral, in_front(sensor))), 0), Tick::Recentered);
                for (y, x, z) in [(30.0, -20.0, 5.0), (0.0, 15.0, 0.0), (-25.0, 10.0, -12.0)] {
                    let head = neutral * from_euler_yxz(y, x, z);
                    let raw = seen(sensor, 0, head, in_front(sensor));
                    let (_, out) = p.step(&timed(raw, 1));
                    let want = webcam.apply(&raw);
                    for (got, want, what) in [(out.yaw, want.yaw, "yaw"), (out.pitch, want.pitch, "pitch"), (out.roll, want.roll, "roll")] {
                        assert_near(got, want, 0.01, &format!("phone {tilt}/{roll}, head turned {heading}: {what}"));
                    }
                }
            }
        }
    }

    #[test]
    fn leans_are_read_level_in_the_frame_the_head_faces() {
        for tilt in [-30.0, 0.0, 25.0] {
            let sensor = phone(35.0, tilt, 0.0);
            let at = in_front(sensor);
            let toward = [-at[0] / 60.0, -at[1] / 60.0, 0.0];
            // The phone's right, the player's left.
            let right = turned(sensor, [1.0, 0.0, 0.0]);
            let mut p = centred(sensor, 0, about(35.0, Z) * level_head(), at);
            let head = about(35.0, Z) * level_head();
            for (along, want) in [(toward, [0.0, 0.0, -10.0]), (right, [-10.0, 0.0, 0.0]), ([0.0, 0.0, 1.0], [0.0, 10.0, 0.0])] {
                let moved = [0, 1, 2].map(|i| at[i] + 10.0 * along[i]);
                let (_, out) = p.step(&timed(seen(sensor, 0, head, moved), 1));
                for (got, want, what) in [(out.x, want[0], "x"), (out.y, want[1], "y"), (out.z, want[2], "z")] {
                    assert_near(got, want, 0.01, &format!("phone tipped {tilt}, lean {want:?}: {what}"));
                }
            }
        }
    }

    #[test]
    fn the_phone_turned_or_tipped_after_the_centre_does_not_move_the_pose() {
        let sensor = phone(35.0, 20.0, 0.0);
        let head = about(35.0, Z) * level_head() * from_euler_yxz(10.0, -15.0, 5.0);
        let at = in_front(sensor);
        let mut p = centred(sensor, 0, head, at);
        for moved in [about(25.0, Z) * sensor, sensor * about(12.0, X), about(-40.0, Z) * sensor * about(-8.0, X)] {
            p.set_sensor(moved, 0, true);
            let (_, out) = p.step(&timed(seen(moved, 0, head, at), 1));
            for (v, what) in [(out.x, "x"), (out.y, "y"), (out.z, "z"), (out.yaw, "yaw"), (out.pitch, "pitch"), (out.roll, "roll")] {
                assert_near(v, 0.0, 0.02, what);
            }
        }
    }

    #[test]
    fn leans_are_read_in_the_heads_own_frame_when_it_faces_off_the_phone() {
        for (tilt, rotation) in [(0.0, 0), (20.0, 90), (-15.0, 270)] {
            let sensor = phone(35.0, tilt, 0.0);
            let at = in_front(sensor);
            let head = about(65.0, Z) * level_head();
            let mut p = centred(sensor, rotation, head, at);
            let forward = turned(about(30.0, Z), [-at[0] / 60.0, -at[1] / 60.0, 0.0]);
            let players_right = turned(about(65.0, Z), [-1.0, 0.0, 0.0]);
            for (along, want) in [(forward, [0.0, 0.0, -10.0]), (players_right, [10.0, 0.0, 0.0]), ([0.0, 0.0, 1.0], [0.0, 10.0, 0.0])] {
                let moved = [0, 1, 2].map(|i| at[i] + 10.0 * along[i]);
                let (_, out) = p.step(&timed(seen(sensor, rotation, head, moved), 1));
                for (got, want, what) in [(out.x, want[0], "x"), (out.y, want[1], "y"), (out.z, want[2], "z")] {
                    assert_near(got, want, 0.01, &format!("phone tipped {tilt}, display {rotation}, lean {want:?}: {what}"));
                }
            }
        }
    }

    #[test]
    fn with_no_trusted_heading_the_camera_is_read_at_each_centre_and_held_between() {
        let sensor = phone(35.0, 15.0, 0.0);
        let head = about(35.0, Z) * level_head();
        let at = in_front(sensor);
        let mut p = centred_with(sensor, 0, false, head, at);
        // The phone tipped back and rolled in its screen's plane after the centre: the camera
        // is held where it was, so the pose moves with the phone until a recenter.
        let moved = sensor * about(10.0, X) * about(-12.0, Z);
        p.set_sensor(moved, 0, false);
        let (_, out) = p.step(&timed(seen(moved, 0, head, at), 1));
        assert!(out.pitch.abs() > 5.0 && out.roll.abs() > 5.0, "held: {out:?}");
        p.request(Reason::Manual);
        let mut t = 33_333_333;
        let taken = loop {
            t += 33_333_333;
            assert!(t < 3_000_000_000, "no centre taken");
            match p.step(&timed(seen(moved, 0, head, at), t)).0 {
                Taken::No => {}
                taken => break taken,
            }
        };
        assert_eq!(taken, Taken::For(Reason::Manual));
        // Levelled by where the phone now is, heading and in-plane roll left out alike: a turn
        // about gravity is yaw alone.
        for yaw in [-40.0, 25.0] {
            let (_, out) = p.step(&timed(seen(moved, 0, about(-yaw, Z) * head, at), t + 1));
            assert_near(out.yaw, yaw, 0.05, "yaw");
            assert_near(out.pitch, 0.0, 0.05, "pitch");
            assert_near(out.roll, 0.0, 0.05, "roll");
        }
    }

    #[test]
    fn a_recenter_is_timed_by_the_frames_whatever_clock_asked_for_it() {
        let sensor = phone(0.0, 10.0, 0.0);
        let head = level_head();
        let at = in_front(sensor);
        let mut p = Phone::new();
        p.set_session_start_recenter(false);
        p.session_reset();
        p.request(Reason::Manual);
        assert_eq!(p.pending(), Some(Reason::Manual), "asked before any frame");
        // Frames on a clock far from any the app keeps: the centre waits out a second's grace,
        // then a second of a still head.
        let t0 = 7_000_000_000_000;
        let mut taken = Vec::new();
        for i in 0..120 {
            let got = p.step(&timed(seen(sensor, 0, head, at), t0 + i * 33_333_333)).0;
            if got != Taken::No {
                taken.push((i, got));
            }
        }
        assert_eq!(taken[0], (0, Taken::Silently));
        let (i, got) = taken[1];
        assert_eq!(got, Taken::For(Reason::Manual));
        assert!((58..=70).contains(&i), "taken at frame {i}");
        assert_eq!(p.pending(), None);
    }

    #[test]
    fn a_centre_taken_before_the_sensors_first_reading_is_taken_again_at_it() {
        let sensor = phone(35.0, 25.0, 0.0);
        let head = about(35.0, Z) * level_head();
        let at = in_front(sensor);
        let mut p = Phone::new();
        p.set_session_start_recenter(false);
        p.session_reset();
        assert_eq!(p.step(&timed(seen(sensor, 0, head, at), 1)).0, Taken::Silently);
        p.set_sensor(sensor, 0, true);
        assert_eq!(p.step(&timed(seen(sensor, 0, head, at), 2)).0, Taken::Silently);
        let (_, out) = p.step(&timed(seen(sensor, 0, about(-20.0, Z) * head, at), 3));
        assert_near(out.yaw, 20.0, 0.02, "yaw");
        assert_near(out.pitch, 0.0, 0.02, "pitch");
        assert_near(out.roll, 0.0, 0.02, "roll");
        p.set_sensor(sensor, 0, true);
        assert_eq!(p.step(&timed(seen(sensor, 0, head, at), 4)).0, Taken::No, "taken again once only");
    }

    #[test]
    fn near_flat_the_heading_last_read_is_kept() {
        let lying_back = phone(35.0, 70.0, 0.0);
        let [mut a, mut b] = [Phone::new(), Phone::new()];
        a.set_sensor(phone(35.0, 0.0, 0.0), 0, false);
        b.set_sensor(phone(-60.0, 0.0, 0.0), 0, false);
        a.set_sensor(lying_back, 0, false);
        b.set_sensor(lying_back, 0, false);
        let apart = crate::quat::geodesic_deg(a.read, b.read);
        assert!((apart - 95.0).abs() < 0.1, "each keeps the heading it read standing: {apart}");
        let standing = phone(35.0, 50.0, 0.0);
        a.set_sensor(standing, 0, false);
        b.set_sensor(standing, 0, false);
        assert!(crate::quat::geodesic_deg(a.read, b.read) < 0.01, "read again once the phone stands up");
    }

    /// Ticks `p` at 30 frames a second from `t` for `s` seconds, the phone at `sensor(t)`, a
    /// still head before it. Returns the time after and what was taken.
    fn run(p: &mut Phone, mut t: f64, s: f64, sensor: impl Fn(f64) -> Quat, head: Quat, at: [f64; 3]) -> (f64, Vec<Taken>) {
        let end = t + s;
        let mut taken = Vec::new();
        while t < end {
            let q = sensor(t);
            p.set_sensor(q, 0, true);
            let got = p.step(&timed(seen(q, 0, head, at), (t * 1e9) as i64)).0;
            if got != Taken::No {
                taken.push(got);
            }
            t += 1.0 / 30.0;
        }
        (t, taken)
    }

    /// A phone that starts at `start`, is centred on a still head over a second, then follows
    /// `moved` from t = 1 for `s` seconds. Returns when DeviceMoved was first pending, if it was.
    fn moved_asks(start: Quat, moved: impl Fn(f64) -> Quat, s: f64) -> Option<f64> {
        let head = about(35.0, Z) * level_head();
        let at = in_front(start);
        let mut p = Phone::new();
        p.set_session_start_recenter(false);
        p.session_reset();
        let (mut t, taken) = run(&mut p, 0.0, 1.0, |_| start, head, at);
        assert_eq!(taken, [Taken::Silently]);
        while t < 1.0 + s {
            run(&mut p, t, 1.0 / 30.0, &moved, head, at);
            t += 1.0 / 30.0;
            if p.pending() == Some(Reason::DeviceMoved) {
                return Some(t);
            }
        }
        None
    }

    /// From `a` to `b` over `over` seconds from t = 1, then left there.
    fn tip(a: Quat, b: Quat, over: f64) -> impl Fn(f64) -> Quat {
        move |t| if t >= 1.0 + over { b } else { crate::quat::slerp(a, b, ((t - 1.0).max(0.0) / over) as f32) }
    }

    #[test]
    fn tipping_the_phone_past_5_degrees_for_a_second_and_a_half_asks_for_a_recenter() {
        let start = phone(35.0, 10.0, 0.0);
        let at = moved_asks(start, tip(start, start * about(7.0, X), 0.5), 4.0).expect("tipped 7 degrees asks");
        // Past 5 degrees at about 1.36 s (5/7 of the way), held 1.5 s.
        assert!((2.83..=2.95).contains(&at), "asked at {at}");
        let rolled = moved_asks(start, tip(start, start * about(7.0, Z), 0.5), 4.0);
        assert!(rolled.is_some(), "rolled in the screen's plane counts as tipped");
        assert_eq!(moved_asks(start, tip(start, start * about(4.0, X), 0.5), 4.0), None, "4 degrees does not");
        assert_eq!(moved_asks(start, tip(start, about(30.0, Z) * start, 0.5), 4.0), None, "a turn does not");
    }

    #[test]
    fn a_session_reset_keeps_where_the_phone_is_for_a_centre_taken_before_its_next_reading() {
        let start = phone(35.0, 10.0, 0.0);
        let head = about(35.0, Z) * level_head();
        let at = in_front(start);
        let mut p = Phone::new();
        p.set_session_start_recenter(false);
        p.set_sensor(start, 0, true);
        p.session_reset();
        assert_eq!(p.step(&timed(seen(start, 0, head, at), 0)).0, Taken::Silently);
        let tipped = tip(start, start * about(7.0, X), 0.5);
        let mut t = 1.0 / 30.0;
        while t < 5.0 && p.pending() != Some(Reason::DeviceMoved) {
            t = run(&mut p, t, 1.0 / 30.0, &tipped, head, at).0;
        }
        assert_eq!(p.pending(), Some(Reason::DeviceMoved), "tipped 7 degrees from where it was at the centre asks");
    }

    #[test]
    fn a_swing_past_15_degrees_asks_for_a_recenter_even_put_back() {
        let start = phone(35.0, 10.0, 0.0);
        let swung = start * about(20.0, X);
        // Out over 0.3 s, held 0.3 s, back over 0.3 s.
        let out_and_back = move |t: f64| match t - 1.0 {
            d if d < 0.3 => crate::quat::slerp(start, swung, (d.max(0.0) / 0.3) as f32),
            d if d < 0.6 => swung,
            d if d < 0.9 => crate::quat::slerp(swung, start, ((d - 0.6) / 0.3) as f32),
            _ => start,
        };
        for offset in 0..8 {
            let late = offset as f64 / 30.0;
            assert!(moved_asks(start, move |t| out_and_back(t - late), 3.0).is_some(), "swung from {late} s in");
        }
        let small = start * about(12.0, X);
        let small_out_and_back = move |t: f64| match t - 1.0 {
            d if d < 0.3 => crate::quat::slerp(start, small, (d.max(0.0) / 0.3) as f32),
            d if d < 0.6 => small,
            d if d < 0.9 => crate::quat::slerp(small, start, ((d - 0.6) / 0.3) as f32),
            _ => start,
        };
        assert_eq!(moved_asks(start, small_out_and_back, 3.0), None, "12 degrees and back does not");
    }

    #[test]
    fn each_frame_is_carried_by_the_display_rotation_it_was_captured_at() {
        let sensor = phone(35.0, 20.0, 5.0);
        let head = about(35.0, Z) * level_head() * from_euler_yxz(0.0, -10.0, 0.0);
        let at = in_front(sensor);
        let mut p = centred(sensor, 0, head, at);
        // The display turns: the sensor's last word is still 0, the frames come turned by 90.
        let (taken, out) = p.step_at(&timed(seen(sensor, 90, about(-25.0, Z) * head, at), 1), 90);
        assert_eq!(taken, Taken::No);
        assert_near(out.yaw, 25.0, 0.02, "yaw");
        assert_near(out.pitch, 0.0, 0.02, "pitch");
        assert_near(out.roll, 0.0, 0.02, "roll");
        // Turning the display is not a move of the phone.
        let mut t = 0.0;
        for rotation in [90, 180, 270] {
            p.set_sensor(sensor, rotation, true);
            for _ in 0..90 {
                t += 1.0 / 30.0;
                let (taken, _) = p.step_at(&timed(seen(sensor, rotation, head, at), (t * 1e9) as i64), rotation);
                assert_eq!((taken, p.pending()), (Taken::No, None), "display {rotation}");
            }
        }
    }
}
