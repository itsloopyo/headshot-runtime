// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! The tracker as an app drives it: frames in on the camera's thread, poses out, the lane on
//! a thread of its own, and the smoothing taken separately so the app can centre the pose in
//! between, on another thread.

use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::Mutex;
use std::thread::JoinHandle;

use headshot::headlock::Signals;
use headshot::nets;
use headshot::output::Output;
use headshot::pose::Pose;
use headshot::publisher::check_fov;
use headshot::smoothing::{Engine, SmoothingParams};
use headshot::tracker::{Clock, Frame, Lane, LaneAnswer, LaneJob, PoseReads, Tracker, POSE_READS_PER_FRAME};
use headshot_ort::{block_on, FrameNets, LaneNets};

pub use headshot_ort::Files;

/// What a frame came to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Read {
    /// Not read: a repeat of the last frame, or ahead of the pace.
    Shed,
    /// Read, and no head was tracked on it.
    NoPose,
    /// Read, with the head as the tracker gives it: not yet anchored at the eyes, centred or smoothed
    /// by [`Session::smooth`]. Under Steady and Headlock the tracker has put it through crate::steady.
    Pose(Pose),
}

struct Reading {
    tracker: Tracker<FrameNets>,
    jobs: Option<Sender<LaneJob>>,
    answers: Receiver<Result<LaneAnswer, nets::Error>>,
    lane: Option<JoinHandle<()>>,
}

impl Reading {
    /// The lane's thread has ended, which it does only by panicking while the session is open:
    /// its panic's message, for the error the frame fails with.
    fn lane_ended(&mut self) -> String {
        let Some(lane) = self.lane.take() else {
            return String::from("the localizer: the lane's thread ended earlier");
        };
        match lane.join() {
            Ok(()) => String::from("the localizer: the lane's thread ended"),
            Err(panic) => format!("the localizer: the lane's thread panicked: {}", crate::panic_message(panic.as_ref())),
        }
    }
}

/// Poses whose signals are kept for [`Session::smooth`]: an app that centres poses on another
/// thread may take one a few frames after it was read, newer ones having come meanwhile.
const KEPT_SIGNALS: usize = 8;

struct Smoothing {
    output: Output,
    /// What the tracker saw of the face's motion on the last frames that gave a pose, by their
    /// capture times, for Headlock.
    signals: VecDeque<(i64, Signals)>,
}

/// Fails for a value that is not finite or is below zero.
fn non_negative(name: &str, v: f64) -> Result<(), String> {
    if v.is_finite() && v >= 0.0 {
        Ok(())
    } else {
        Err(format!("{name} is {v}: it is to be a finite number, 0 or more"))
    }
}

pub struct Session {
    // Taken before `smoothing` wherever both are held.
    reading: Mutex<Reading>,
    smoothing: Mutex<Smoothing>,
}

pub(crate) fn check_filter_params(params: &SmoothingParams, lead_s: f64) -> Result<(), String> {
    let SmoothingParams {
        accela_rotation_deadzone,
        accela_position_deadzone,
        accela_rotation_smoothing,
        accela_position_smoothing,
        one_euro_pos_min_cutoff,
        one_euro_pos_beta,
        one_euro_rot_min_cutoff,
        one_euro_rot_beta,
    } = *params;
    non_negative("Accela's rotation deadzone", accela_rotation_deadzone)?;
    non_negative("Accela's position deadzone", accela_position_deadzone)?;
    non_negative("Accela's rotation smoothing", accela_rotation_smoothing)?;
    non_negative("Accela's position smoothing", accela_position_smoothing)?;
    non_negative("One Euro's position min cutoff", one_euro_pos_min_cutoff)?;
    non_negative("One Euro's position beta", one_euro_pos_beta)?;
    non_negative("One Euro's rotation min cutoff", one_euro_rot_min_cutoff)?;
    non_negative("One Euro's rotation beta", one_euro_rot_beta)?;
    non_negative("One Euro's lead", lead_s)?;
    for (axes, min_cutoff, beta) in [("position", one_euro_pos_min_cutoff, one_euro_pos_beta), ("rotation", one_euro_rot_min_cutoff, one_euro_rot_beta)] {
        if min_cutoff == 0.0 && beta == 0.0 {
            return Err(format!("One Euro's {axes} min cutoff and beta are both 0, a filter that never moves"));
        }
    }
    Ok(())
}

impl Session {
    /// Loads the nets from `files` and reads each once on a blank input, so the first frame
    /// does not wait on what a first read sets up, then starts the lane's thread. `clock` is
    /// the clock the frames' capture times are on.
    pub fn open(files: &Files, clock: Clock, fov_deg: f64) -> Result<Session, String> {
        check_fov(fov_deg)?;
        let mut frame_nets = FrameNets::load(files).map_err(|e| e.to_string())?;
        let mut lane_nets = LaneNets::load(files).map_err(|e| e.to_string())?;
        block_on(nets::warm(&mut frame_nets, &mut lane_nets, POSE_READS_PER_FRAME)).map_err(|e| e.to_string())?;

        let (jobs, jobs_rx) = mpsc::channel::<LaneJob>();
        let (answers_tx, answers) = mpsc::channel();
        let lane = std::thread::Builder::new()
            .name("headshot-lane".into())
            .spawn(move || {
                let mut lane = Lane::new(lane_nets, clock);
                for job in jobs_rx {
                    if answers_tx.send(block_on(lane.run(job))).is_err() {
                        break;
                    }
                }
            })
            .map_err(|e| format!("starting the lane's thread: {e}"))?;
        Ok(Session {
            reading: Mutex::new(Reading { tracker: Tracker::new(frame_nets, clock, fov_deg), jobs: Some(jobs), answers, lane: Some(lane) }),
            smoothing: Mutex::new(Smoothing { output: Output::webcam_default(), signals: VecDeque::with_capacity(KEPT_SIGNALS) }),
        })
    }

    pub fn set_fov(&self, fov_deg: f64) -> Result<(), String> {
        check_fov(fov_deg)?;
        self.reading.lock().expect("the tracker").tracker.set_fov(fov_deg);
        Ok(())
    }

    /// The pose reads by the names [`PoseReads::from_name`] takes.
    pub fn set_pose_reads(&self, name: &str) -> Result<(), String> {
        let reads = PoseReads::from_name(name).ok_or_else(|| format!("no pose reads called {name:?}: all, spread, four, two or one"))?;
        self.reading.lock().expect("the tracker").tracker.set_pose_reads(reads);
        Ok(())
    }

    /// The frames turned another way at the same size: the head is let go and found again,
    /// and the smoothing starts again from it.
    pub fn restart(&self) {
        let mut reading = self.reading.lock().expect("the tracker");
        reading.tracker.restart();
        let mut smoothing = self.smoothing.lock().expect("the smoothing");
        smoothing.output.restart_filters();
        smoothing.signals.clear();
    }

    /// The smoothing starts again from the next pose, as at a centre taken.
    pub fn restart_smoothing(&self) {
        self.smoothing.lock().expect("the smoothing").output.restart_filters();
    }

    /// The smoothing by the names [`Engine::from_name`] and [`Engine::after_headlock_from_name`]
    /// take, and its knobs as [`Output::set_knobs`] takes them.
    pub fn set_smoothing(&self, engine: &str, after_headlock_engine: &str, knob: f64, moves: f64, after_headlock: f64) -> Result<(), String> {
        let engine = Engine::from_name(engine)?;
        let after_engine = Engine::after_headlock_from_name(Some(after_headlock_engine))?;
        non_negative("the knob", knob)?;
        non_negative("moves", moves)?;
        non_negative("after Headlock", after_headlock)?;
        self.smoothing.lock().expect("the smoothing").output.set_smoothing(engine, after_engine, knob, moves, after_headlock)
    }

    /// Accela's and One Euro's parameters one by one, after [`Session::set_smoothing`], as
    /// [`Output::set_filter_params`] takes them.
    pub fn set_filter_params(&self, params: SmoothingParams, lead_s: f64) -> Result<(), String> {
        check_filter_params(&params, lead_s)?;
        self.smoothing.lock().expect("the smoothing").output.set_filter_params(params, lead_s);
        Ok(())
    }

    /// One camera frame: its luma plane, upright and not mirrored, `width` bytes a row with no
    /// padding.
    pub fn frame(&self, luma: &[u8], width: usize, height: usize, capture_ns: i64) -> Result<Read, String> {
        assert_eq!(Some(luma.len()), width.checked_mul(height), "a frame's luma is width times height bytes");
        let engine = self.smoothing.lock().expect("the smoothing").output.engine();
        let mut guard = self.reading.lock().expect("the tracker");
        let r = &mut *guard;
        match r.answers.try_recv() {
            Ok(answer) => r.tracker.lane_answer(answer),
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => return Err(r.lane_ended()),
        }
        r.tracker.set_registering(engine == Engine::Headlock);
        r.tracker.set_steadying(engine.steadies());
        if !r.tracker.admit(&Frame { luma, width, height, capture_ns }).map_err(|e| e.to_string())? {
            return Ok(Read::Shed);
        }
        if let Some(job) = r.tracker.take_lane_job() {
            if r.jobs.as_ref().expect("the lane runs while the session is open").send(job).is_err() {
                return Err(r.lane_ended());
            }
        }
        let Some(pose) = block_on(r.tracker.track()).map_err(|e| e.to_string())? else {
            return Ok(Read::NoPose);
        };
        // Kept under the tracker's lock, so a restart cannot fall between the read and this.
        let mut smoothing = self.smoothing.lock().expect("the smoothing");
        if smoothing.signals.len() == KEPT_SIGNALS {
            smoothing.signals.pop_front();
        }
        smoothing.signals.push_back((pose.capture_ns, r.tracker.signals()));
        Ok(Read::Pose(pose))
    }

    /// Smooths a pose the app has centred, one [`Session::frame`] gave, with what the tracker
    /// saw of the face's motion on its frame. None for a pose the smoothing no longer holds: one
    /// from before a restart, which can come from a frame read while the restart was made, or
    /// more than [`KEPT_SIGNALS`] poses back.
    pub fn smooth(&self, centred: &Pose) -> Option<Pose> {
        let mut smoothing = self.smoothing.lock().expect("the smoothing");
        let signals = smoothing.signals.iter().rev().find(|(at, _)| *at == centred.capture_ns).map(|(_, s)| *s)?;
        Some(smoothing.output.smooth(centred, &signals))
    }

    /// The tracker's status, as the native tracker writes it: JSON. Waits for a frame being read.
    pub fn status(&self) -> String {
        serde_json::to_string(&self.reading.lock().expect("the tracker").tracker.status()).expect("the status is plain data")
    }
}

impl Session {
    /// Stops the lane's thread, after the job it is on, and fails with its panic if it panicked
    /// and no frame has reported it yet.
    pub fn close(mut self) -> Result<(), String> {
        self.stop_lane()
    }

    fn stop_lane(&mut self) -> Result<(), String> {
        // A frame that panicked poisoned the lock; the lane's thread is still to be stopped.
        let reading = self.reading.get_mut().unwrap_or_else(|poisoned| poisoned.into_inner());
        reading.jobs = None;
        match reading.lane.take().map(JoinHandle::join) {
            Some(Err(panic)) => Err(format!("the lane's thread panicked: {}", crate::panic_message(panic.as_ref()))),
            _ => Ok(()),
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Err(why) = self.stop_lane() {
            // A second panic while one unwinds would abort the process.
            if !std::thread::panicking() {
                panic!("{why}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::check_filter_params;
    use headshot::smoothing::SmoothingParams;

    #[test]
    fn one_euro_with_no_cutoff_and_no_beta_is_refused() {
        let good = SmoothingParams::from_knob(0.5);
        assert!(check_filter_params(&good, 0.0).is_ok());
        let still_rot = SmoothingParams { one_euro_rot_min_cutoff: 0.0, one_euro_rot_beta: 0.0, ..good };
        let still_pos = SmoothingParams { one_euro_pos_min_cutoff: 0.0, one_euro_pos_beta: 0.0, ..good };
        assert!(check_filter_params(&still_rot, 0.0).unwrap_err().contains("rotation"));
        assert!(check_filter_params(&still_pos, 0.0).unwrap_err().contains("position"));
        assert!(check_filter_params(&SmoothingParams { one_euro_rot_min_cutoff: 0.0, ..good }, 0.0).is_ok(), "a beta alone still moves it");
        assert!(check_filter_params(&SmoothingParams { accela_rotation_smoothing: f64::NAN, ..good }, 0.0).is_err());
    }
}
