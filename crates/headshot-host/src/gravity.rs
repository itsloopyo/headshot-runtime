// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! On iOS the camera's tilt is the device's: the front camera's up, from Core Motion's gravity,
//! in place of measuring it with a net. [`Levelling`] decides when a reading is good to level by
//! and which way up the frames are; [`Motion`] (iOS only) reads Core Motion, in motion.m.
//!
//! The camera (camera/macos.m) turns its frames by AVFoundation's rotation coordinator, so that
//! the world is upright in them, as the device is turned: by an angle that is the device's turn
//! plus one fixed for each camera by how it is mounted (90 on the iPhones up to the 16 for
//! portrait, 0 on the 17 Pro's, as Apple's forums report). So the frames' turn is the device's
//! turn, the screen angle [`camera_tilt::up_from_core_motion_gravity`] takes, only once that
//! fixed angle is known. It is learnt from a reading whose turn is plain from gravity alone
//! ([`camera_tilt::plain_turn_from_core_motion_gravity`]), and from then on the frames' turn
//! says the device's: a device lying near flat, where gravity does not say which way up it is,
//! is levelled too, and so is one held past a diagonal before the coordinator has turned its frames.

use headshot::camera_tilt;

/// Gravity is the mean of this long's readings, all with the frames at one turn.
pub const MEAN_NS: i64 = 1_000_000_000;
const LEAST_READINGS: usize = 5;
/// A device moved more than this between the readings of a mean, in degrees, is not taken as held still.
pub const STILL_DEG: f64 = 10.0;
/// With no reading at all for this long after the camera started, Core Motion is taken as giving none.
pub const FIRST_NS: i64 = 2_000_000_000;
/// With no reading to level by for this long, the app is told why, once for each start and each turn of the frames.
pub const UNCLEAR_NS: i64 = 5_000_000_000;
/// Levelled, the device held still with its camera's up this far from the up levelled by is levelled again, in degrees:
/// as when it is picked up from lying flat. (Under it, a hand's sway does not restart the centre's filters.)
pub const RELEVEL_DEG: f64 = 10.0;

/// What a step of [`Levelling`] asks of the host.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    Nothing,
    /// Level the centre by this up, in the camera's axes (x right, y down, z forward).
    Level([f64; 3]),
    /// The frames turned since the last level: take the centre as level again until the next.
    Unlevel,
    /// No reading came within [`FIRST_NS`]: the levelling ends.
    NoMotion,
    /// Nothing to level by for [`UNCLEAR_NS`]: the device was moving, or lay too flat to say which way up its frames
    /// are before that was learnt. Told once for each start and each turn of the frames; the levelling goes on.
    Unclear,
}

/// Core Motion's gravity, in g on the device's axes, and when it was read, in seconds on Core Motion's clock.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading {
    pub gravity_g: [f64; 3],
    pub at_s: f64,
}

/// Levels the front camera by the device's gravity: fed, at each frame, the newest reading and the turn the camera's
/// frames are given at (clockwise, in degrees), it levels once a second's readings are still, again each time the
/// frames turn, at a recenter, and again when a still second's up is [`RELEVEL_DEG`] from the one levelled by.
#[derive(Debug)]
pub struct Levelling {
    started_ns: i64,
    /// When the last level was taken, or the levelling began or was undone: the time since counts toward UNCLEAR_NS.
    waiting_since_ns: i64,
    told_unclear: bool,
    any_reading: bool,
    last_at_s: Option<f64>,
    /// The frames' turn at the device's turn 0: the camera's mount, once learnt.
    mount_deg: Option<f64>,
    /// The frames' turn the centre is levelled for, and the up it is levelled by, once it is.
    levelled: Option<(f64, [f64; 3])>,
    /// A recenter came: the next still second is levelled by, within [`RELEVEL_DEG`] or not.
    again: bool,
    window: Vec<[f64; 3]>,
    window_turn: f64,
    window_from_s: f64,
}

impl Levelling {
    pub fn new(now_ns: i64) -> Levelling {
        Levelling {
            started_ns: now_ns,
            waiting_since_ns: now_ns,
            told_unclear: false,
            any_reading: false,
            last_at_s: None,
            mount_deg: None,
            levelled: None,
            again: false,
            window: Vec::new(),
            window_turn: f64::NAN,
            window_from_s: 0.0,
        }
    }

    /// Levels again by the next second held still from now on, the centre levelled as it is until then.
    pub fn level_again(&mut self) {
        self.again = true;
        self.window.clear();
    }

    pub fn step(&mut self, reading: Option<Reading>, turn_deg: f64, now_ns: i64) -> Step {
        let turn_deg = turn_deg.rem_euclid(360.0);
        if let Some((at, _)) = self.levelled {
            if at != turn_deg {
                self.levelled = None;
                self.window.clear();
                self.waiting_since_ns = now_ns;
                self.told_unclear = false;
                return Step::Unlevel;
            }
        }
        let Some(r) = reading else {
            if !self.any_reading && now_ns - self.started_ns >= FIRST_NS {
                return Step::NoMotion;
            }
            return self.unclear(now_ns);
        };
        self.any_reading = true;
        // (Core Motion hands out its newest reading: one already taken is not counted twice.)
        if self.last_at_s.replace(r.at_s) == Some(r.at_s) {
            return self.unclear(now_ns);
        }
        if self.window.is_empty() || self.window_turn != turn_deg {
            self.window.clear();
            self.window_turn = turn_deg;
            self.window_from_s = r.at_s;
        }
        self.window.push(r.gravity_g);
        if self.window.len() < LEAST_READINGS || ((r.at_s - self.window_from_s) * 1e9) < MEAN_NS as f64 {
            return self.unclear(now_ns);
        }
        let readings = std::mem::take(&mut self.window);
        let Some(gravity) = still_mean(&readings) else { return self.unclear(now_ns) };
        // (The frames are turned by the coordinator's idea of the device's turn, which may lag gravity's: once the
        // mount is known the frames' turn is taken as it is. Gravity's own turn only teaches the mount.)
        let mount = match self.mount_deg {
            Some(mount) => mount,
            None => match camera_tilt::plain_turn_from_core_motion_gravity(gravity) {
                Some(device_turn) => *self.mount_deg.insert((turn_deg - device_turn).rem_euclid(360.0)),
                None => return self.unclear(now_ns),
            },
        };
        let up = camera_tilt::up_from_core_motion_gravity(gravity, (turn_deg - mount).rem_euclid(360.0)).expect("a mean of still readings, made one g long, is gravity's strength");
        if let Some((_, levelled)) = self.levelled.filter(|_| !self.again) {
            let cos: f64 = up.iter().zip(levelled).map(|(a, b)| a * b).sum();
            if cos >= RELEVEL_DEG.to_radians().cos() {
                return Step::Nothing;
            }
        }
        self.again = false;
        self.levelled = Some((turn_deg, up));
        Step::Level(up)
    }

    fn unclear(&mut self, now_ns: i64) -> Step {
        if self.levelled.is_some() || self.told_unclear || now_ns - self.waiting_since_ns < UNCLEAR_NS {
            return Step::Nothing;
        }
        self.told_unclear = true;
        Step::Unclear
    }
}

/// The readings' mean direction at one g, or None when one is more than [`STILL_DEG`] from it.
fn still_mean(readings: &[[f64; 3]]) -> Option<[f64; 3]> {
    let mut sum = [0.0; 3];
    for g in readings {
        for (s, v) in sum.iter_mut().zip(g) {
            *s += v;
        }
    }
    let n = sum.iter().map(|v| v * v).sum::<f64>().sqrt();
    if n == 0.0 {
        return None;
    }
    let mean = sum.map(|v| v / n);
    let least_cos = STILL_DEG.to_radians().cos();
    readings
        .iter()
        .all(|g| {
            let len = g.iter().map(|v| v * v).sum::<f64>().sqrt();
            len > 0.0 && g.iter().zip(mean).map(|(a, b)| a * b).sum::<f64>() / len >= least_cos
        })
        .then_some(mean)
}

/// Core Motion's device motion, read as the frames come (motion.m).
#[cfg(target_os = "ios")]
pub struct Motion(*mut std::ffi::c_void);

// SAFETY: a CMMotionManager, whose newest reading may be taken from any thread; it is read and stopped from one at a time.
#[cfg(target_os = "ios")]
unsafe impl Send for Motion {}

#[cfg(target_os = "ios")]
extern "C" {
    fn hs_motion_start(interval_s: f64, error: *mut *mut std::ffi::c_char) -> *mut std::ffi::c_void;
    fn hs_motion_gravity(motion: *mut std::ffi::c_void, gravity: *mut f64, at_s: *mut f64) -> i32;
    fn hs_motion_stop(motion: *mut std::ffi::c_void);
    fn hs_motion_free(s: *mut std::ffi::c_char);
}

#[cfg(target_os = "ios")]
impl Motion {
    /// Starts Core Motion's device motion, 30 readings a second. Why not, when the device has none.
    pub fn start() -> Result<Motion, String> {
        let mut error = std::ptr::null_mut();
        // SAFETY: the error is a place for a string, which the C side makes with strdup.
        let handle = unsafe { hs_motion_start(1.0 / 30.0, &mut error) };
        if handle.is_null() {
            // SAFETY: a string from hs_motion_start, freed once.
            let why = unsafe {
                let why = if error.is_null() { String::from("Core Motion did not start") } else { std::ffi::CStr::from_ptr(error).to_string_lossy().into_owned() };
                hs_motion_free(error);
                why
            };
            return Err(why);
        }
        Ok(Motion(handle))
    }

    /// The newest reading, None before the first.
    pub fn reading(&self) -> Option<Reading> {
        let (mut gravity_g, mut at_s) = ([0.0; 3], 0.0);
        // SAFETY: the handle is started and not stopped; three doubles and one to write.
        (unsafe { hs_motion_gravity(self.0, gravity_g.as_mut_ptr(), &mut at_s) } != 0).then_some(Reading { gravity_g, at_s })
    }
}

#[cfg(target_os = "ios")]
impl Drop for Motion {
    fn drop(&mut self) {
        // SAFETY: the handle is from hs_motion_start and stopped once.
        unsafe { hs_motion_stop(self.0) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: i64 = 1_000_000;
    const UPRIGHT: [f64; 3] = [0.0, -1.0, 0.0];
    const TOP_LEFT: [f64; 3] = [-1.0, 0.0, 0.0];

    /// Readings of `gravity` every 33 ms from `from_ms` for `count`, the frames at `turn`: the last step's answer.
    fn feed(l: &mut Levelling, gravity: [f64; 3], turn: f64, from_ms: i64, count: i64) -> Vec<Step> {
        (0..count)
            .map(|i| {
                let t = from_ms + 33 * i;
                l.step(Some(Reading { gravity_g: gravity, at_s: t as f64 / 1000.0 }), turn, t * MS)
            })
            .filter(|s| *s != Step::Nothing)
            .collect()
    }

    fn level_of(steps: &[Step]) -> [f64; 3] {
        match steps {
            [Step::Level(up)] => *up,
            other => panic!("one level, not {other:?}"),
        }
    }

    fn assert_level(up: [f64; 3]) {
        let (roll, pitch) = camera_tilt::roll_pitch_from_up(up);
        assert!(roll.abs() < 1e-9 && pitch.abs() < 1e-9, "a level camera, not roll {roll} pitch {pitch}");
    }

    fn tipped_back(gravity: [f64; 3], deg: f64) -> [f64; 3] {
        let (s, c) = deg.to_radians().sin_cos();
        [gravity[0] * c, gravity[1] * c, -s]
    }

    #[test]
    fn a_second_held_still_upright_levels_once_and_again_only_when_the_device_tips_far() {
        let mut l = Levelling::new(0);
        let steps = feed(&mut l, tipped_back(UPRIGHT, 20.0), 90.0, 0, 40);
        let (roll, pitch) = camera_tilt::roll_pitch_from_up(level_of(&steps));
        assert!(roll.abs() < 1e-9 && (pitch.to_degrees() - 20.0).abs() < 1e-9);
        assert_eq!(feed(&mut l, tipped_back(UPRIGHT, 26.0), 90.0, 2000, 60), [], "levelled, a sway under RELEVEL_DEG changes nothing");
        // Tipped up from 20 back to upright, 20 degrees: levelled again.
        assert_level(level_of(&feed(&mut l, UPRIGHT, 90.0, 4000, 70)));
    }

    #[test]
    fn a_recenter_levels_by_a_small_move_once() {
        let mut l = Levelling::new(0);
        level_of(&feed(&mut l, tipped_back(UPRIGHT, 20.0), 90.0, 0, 40));
        let moved = tipped_back(UPRIGHT, 26.0);
        assert_eq!(feed(&mut l, moved, 90.0, 2000, 60), []);
        l.level_again();
        let (_, pitch) = camera_tilt::roll_pitch_from_up(level_of(&feed(&mut l, moved, 90.0, 4000, 70)));
        assert!((pitch.to_degrees() - 26.0).abs() < 1e-9, "pitch {}", pitch.to_degrees());
    }

    #[test]
    fn a_known_mount_is_kept_when_gravity_is_past_a_diagonal_the_frames_have_not_turned_for() {
        let mut l = Levelling::new(0);
        assert_level(level_of(&feed(&mut l, UPRIGHT, 90.0, 0, 40)));
        // Rolled 70 degrees toward its top to the left and held, the coordinator not yet turned: the frames are still
        // upright ones, and the camera is rolled 70 degrees in them.
        let a = 70f64.to_radians();
        let rolled = [-a.sin(), -a.cos(), 0.0];
        let (roll, _) = camera_tilt::roll_pitch_from_up(level_of(&feed(&mut l, rolled, 90.0, 2000, 70)));
        assert!((roll.to_degrees() - 70.0).abs() < 1e-9, "roll {}", roll.to_degrees());
        // The frames turn: the mount of 90 still holds, and the camera is rolled 70 - 90 degrees in the turned frames.
        assert_eq!(feed(&mut l, rolled, 180.0, 5000, 1), [Step::Unlevel]);
        let (roll, _) = camera_tilt::roll_pitch_from_up(level_of(&feed(&mut l, rolled, 180.0, 5100, 40)));
        assert!((roll.to_degrees() + 20.0).abs() < 1e-9, "roll {}", roll.to_degrees());
    }

    #[test]
    fn a_device_on_its_side_levels_and_its_turn_is_learnt_for_lying_flat() {
        let mut l = Levelling::new(0);
        // The frames at 180 with the top to the left: the iPhones' mount of 90.
        assert_level(level_of(&feed(&mut l, TOP_LEFT, 180.0, 0, 40)));
        // Turned back upright and laid near flat, its top a little up: gravity alone says nothing, the mount does.
        let flat = tipped_back(UPRIGHT, 75.0);
        assert_eq!(camera_tilt::plain_turn_from_core_motion_gravity(flat), None);
        assert_eq!(feed(&mut l, flat, 90.0, 2000, 1), [Step::Unlevel]);
        let (roll, pitch) = camera_tilt::roll_pitch_from_up(level_of(&feed(&mut l, flat, 90.0, 2100, 40)));
        assert!(roll.abs() < 1e-9 && (pitch.to_degrees() - 75.0).abs() < 1e-9, "roll {roll}, pitch {}", pitch.to_degrees());
    }

    #[test]
    fn another_mount_is_learnt_the_same_way() {
        // (The iPhone 17 Pro's front camera: its frames are at 0 with the device upright.)
        let mut l = Levelling::new(0);
        assert_level(level_of(&feed(&mut l, UPRIGHT, 0.0, 0, 40)));
        let flat = tipped_back(TOP_LEFT, 70.0);
        assert_eq!(feed(&mut l, flat, 90.0, 2000, 1), [Step::Unlevel]);
        let (roll, pitch) = camera_tilt::roll_pitch_from_up(level_of(&feed(&mut l, flat, 90.0, 2100, 40)));
        assert!(roll.abs() < 1e-9 && (pitch.to_degrees() - 70.0).abs() < 1e-9);
    }

    #[test]
    fn lying_flat_before_the_mount_is_learnt_is_told_of_once_and_levels_when_lifted() {
        let mut l = Levelling::new(0);
        let flat = tipped_back(UPRIGHT, 80.0);
        assert_eq!(feed(&mut l, flat, 90.0, 0, 200), [Step::Unclear]);
        // (The first second after it is lifted mixes lying and held, and is not still.)
        assert_level(level_of(&feed(&mut l, UPRIGHT, 90.0, 7000, 80)));
    }

    #[test]
    fn a_device_moving_is_not_levelled_by() {
        let mut l = Levelling::new(0);
        let mut steps = Vec::new();
        for i in 0..200i64 {
            let a = (i as f64 * 0.2).sin() * 0.5;
            let t = 33 * i;
            steps.push(l.step(Some(Reading { gravity_g: [a.sin(), -a.cos(), 0.0], at_s: t as f64 / 1000.0 }), 90.0, t * MS));
        }
        assert_eq!(steps.into_iter().filter(|s| *s != Step::Nothing).collect::<Vec<_>>(), [Step::Unclear]);
    }

    #[test]
    fn readings_taken_twice_and_a_turn_inside_a_second_do_not_count() {
        let mut l = Levelling::new(0);
        // Four readings over 1.2 s, each handed out at fifteen frames: four readings, under the five a mean needs.
        for k in 0..4i64 {
            for f in 0..15i64 {
                let t = 400 * k + 26 * f;
                assert_eq!(l.step(Some(Reading { gravity_g: UPRIGHT, at_s: 0.4 * k as f64 }), 90.0, t * MS), Step::Nothing);
            }
        }
        assert_eq!(l.step(Some(Reading { gravity_g: UPRIGHT, at_s: 1.6 }), 90.0, 1600 * MS), Step::Level([0.0, -1.0, 0.0]));
        // Half a second at a new turn, then the frames turn again: the second starts again.
        assert_eq!(feed(&mut l, UPRIGHT, 0.0, 2000, 1), [Step::Unlevel]);
        assert_eq!(feed(&mut l, UPRIGHT, 0.0, 2033, 15), []);
        assert_eq!(feed(&mut l, UPRIGHT, 180.0, 2600, 1), []);
        assert_eq!(feed(&mut l, UPRIGHT, 180.0, 2633, 25), [], "under a second since the turn");
        assert_eq!(feed(&mut l, UPRIGHT, 180.0, 3458, 10).len(), 1);
    }

    #[test]
    fn no_reading_at_all_ends_it() {
        let mut l = Levelling::new(100 * MS);
        assert_eq!(l.step(None, 90.0, 1000 * MS), Step::Nothing);
        assert_eq!(l.step(None, 90.0, 2100 * MS), Step::NoMotion);
        let mut l = Levelling::new(0);
        feed(&mut l, tipped_back(UPRIGHT, 85.0), 90.0, 0, 3);
        assert_eq!(l.step(None, 90.0, 2100 * MS), Step::Nothing, "a reading came");
    }
}
