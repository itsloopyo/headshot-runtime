// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! Which camera frames the tracker reads. The tracker asks for a gap between reads; the
//! schedule reads every camera frame, every second one, every third, whichever is the
//! fewest frames that covers the gap, so the poses stay evenly spaced. A gap that is not a
//! whole number of camera frames gave reads 33, 17 and 17 ms apart off a 60 fps camera
//! with 22 ms asked for, and a game that spaces poses evenly turns that into a view that
//! speeds up and slows down.

/// The tracker runs at most this often; a faster camera has frames shed.
pub const INFERENCE_TARGET_HZ: i64 = 60;
const MIN_INTERVAL_US: i64 = 1_000_000 / INFERENCE_TARGET_HZ;
/// Never paced slower than this.
const MAX_INTERVAL_US: i64 = 1_000_000 / 15;
const ADAPT_WINDOW_MS: i64 = 2_000;
/// Frame costs a pace is not changed on fewer of, however long the window.
const ADAPT_MIN_SAMPLES: usize = 15;

/// Camera gaps the frame interval is the mean of.
const GAPS: usize = 30;
/// A gap this many times the mean of the shorter ones is a dropped frame or a stall, and is
/// left out of the mean.
const LONG_GAP: f64 = 1.6;
/// How far past a whole number of camera frames the asked gap may be and still count as
/// that number: 60 reads a second asked of a 59.94 fps camera reads every frame.
const OVER: f64 = 0.1;

/// The gap the tracker asks between reads, and the [`Schedule`] that keeps to it. Paced to
/// the median frame cost over two seconds: slower at once when frames cost more than the
/// period, faster by 15% at a time with 30% headroom, so it cannot oscillate. Between 15 Hz
/// and [`INFERENCE_TARGET_HZ`].
#[derive(Debug, Clone)]
pub(crate) struct Pace {
    schedule: Schedule,
    interval_us: i64,
    window_t0_ms: Option<i64>,
    samples: Vec<f32>,
}

impl Pace {
    pub(crate) fn new() -> Pace {
        Pace { schedule: Schedule::default(), interval_us: MIN_INTERVAL_US, window_t0_ms: None, samples: Vec::with_capacity(128) }
    }

    /// Whether the camera frame captured at `capture_us` is read.
    pub(crate) fn admit(&mut self, capture_us: i64) -> bool {
        self.schedule.admit(capture_us, self.interval_us)
    }

    /// The rate the tracker paces itself to.
    pub(crate) fn hz(&self) -> f32 {
        1e6 / self.interval_us as f32
    }

    /// Takes the cost of a frame that published a pose, at `now_ms` on the tracker's clock.
    pub(crate) fn adapt(&mut self, frame_ms: f32, now_ms: i64) {
        self.samples.push(frame_ms);
        let t0 = *self.window_t0_ms.get_or_insert(now_ms);
        if now_ms - t0 < ADAPT_WINDOW_MS || self.samples.len() < ADAPT_MIN_SAMPLES {
            return;
        }
        self.samples.sort_by(f32::total_cmp);
        let median_us = (self.samples[self.samples.len() / 2] * 1000.0) as i64;
        self.samples.clear();
        self.window_t0_ms = Some(now_ms);
        if median_us > self.interval_us {
            self.interval_us = MAX_INTERVAL_US.min(median_us * 11 / 10);
        } else if median_us * 100 < self.interval_us * 70 {
            self.interval_us = MIN_INTERVAL_US.max(self.interval_us * 85 / 100);
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Schedule {
    last_us: Option<i64>,
    gaps: Vec<i64>,
    next: usize,
    next_due_us: i64,
}

impl Schedule {
    /// Takes a camera frame's time and the gap asked for between reads, and says whether
    /// this frame is read. A frame up to half a camera frame early is on time, so the
    /// camera's jitter does not push a read to the frame after.
    pub fn admit(&mut self, now_us: i64, interval_us: i64) -> bool {
        if let Some(gap) = self.last_us.map(|last| now_us - last).filter(|&gap| gap > 0) {
            if self.gaps.len() < GAPS {
                self.gaps.push(gap);
            } else {
                self.gaps[self.next] = gap;
            }
            self.next = (self.next + 1) % GAPS;
        }
        self.last_us = Some(now_us);
        let camera_us = self.camera_interval_us().unwrap_or(interval_us);
        if now_us + camera_us / 2 < self.next_due_us {
            return false;
        }
        let frames = ((interval_us as f64 / camera_us as f64 - OVER).ceil() as i64).max(1);
        self.next_due_us = now_us + frames * camera_us;
        true
    }

    /// The camera's frame interval, once it has sent enough frames to say: the mean gap
    /// between them, which jitter in their times cancels out of, without the long gaps a
    /// dropped frame or a stall leaves.
    fn camera_interval_us(&self) -> Option<i64> {
        if self.gaps.len() < GAPS {
            return None;
        }
        let mut sorted: [i64; GAPS] = self.gaps.as_slice().try_into().expect("at most GAPS gaps are kept");
        sorted.sort_unstable();
        let mut sum: i64 = sorted.iter().sum();
        let mut kept = GAPS;
        while kept > 1 {
            let longest = sorted[kept - 1];
            let mean_of_rest = (sum - longest) as f64 / (kept - 1) as f64;
            if longest as f64 <= LONG_GAP * mean_of_rest {
                break;
            }
            sum -= longest;
            kept -= 1;
        }
        Some(sum / kept as i64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The gaps between reads, in camera frames, over `frames` frames `camera_us` apart
    /// with `jitter_us` added to each in turn, after the camera's interval is known.
    fn read_gaps(camera_us: i64, jitter_us: &[i64], interval_us: i64, frames: usize) -> Vec<usize> {
        let mut schedule = Schedule::default();
        let mut read = Vec::new();
        for n in 0..frames {
            let t = 1_000_000 + n as i64 * camera_us + jitter_us[n % jitter_us.len()];
            if schedule.admit(t, interval_us) && n > 2 * GAPS {
                read.push(n);
            }
        }
        read.windows(2).map(|w| w[1] - w[0]).collect()
    }

    #[test]
    fn a_60_fps_camera_is_read_every_frame_when_a_read_fits_in_one() {
        assert!(read_gaps(16_667, &[0], 16_666, 300).iter().all(|&g| g == 1));
        assert!(read_gaps(16_683, &[0], 16_666, 300).iter().all(|&g| g == 1));
    }

    #[test]
    fn a_gap_longer_than_a_camera_frame_reads_every_second_frame_evenly() {
        for interval_us in [18_700, 22_000, 30_000, 33_333] {
            assert!(read_gaps(16_667, &[0], interval_us, 300).iter().all(|&g| g == 2), "{interval_us}");
        }
        assert!(read_gaps(16_667, &[0], 36_000, 300).iter().all(|&g| g == 3));
    }

    #[test]
    fn jitter_under_half_a_camera_frame_does_not_change_which_frames_are_read() {
        let jitter = [0, 3_000, -3_500, 1_500, -2_000, 3_500, -1_000];
        assert!(read_gaps(16_667, &jitter, 16_666, 600).iter().all(|&g| g == 1));
        assert!(read_gaps(16_667, &jitter, 22_000, 600).iter().all(|&g| g == 2));
        assert!(read_gaps(33_333, &jitter, 33_333, 600).iter().all(|&g| g == 1));
    }

    #[test]
    fn a_30_fps_camera_is_read_every_frame_at_any_gap_up_to_its_own() {
        for interval_us in [16_666, 22_000, 33_333] {
            assert!(read_gaps(33_333, &[0], interval_us, 300).iter().all(|&g| g == 1), "{interval_us}");
        }
        assert!(read_gaps(33_333, &[0], 66_666, 300).iter().all(|&g| g == 2));
    }

    #[test]
    fn a_camera_faster_than_the_tracker_is_thinned_to_the_gap() {
        assert!(read_gaps(8_333, &[0], 16_666, 600).iter().all(|&g| g == 2));
    }

    #[test]
    fn a_stall_is_not_repaid_as_a_burst() {
        let mut schedule = Schedule::default();
        let mut t = 1_000_000;
        for _ in 0..60 {
            schedule.admit(t, 33_333);
            t += 16_667;
        }
        t += 2_000_000;
        let read: Vec<bool> = (0..6).map(|n| schedule.admit(t + n * 16_667, 33_333)).collect();
        assert_eq!(read, [true, false, true, false, true, false]);
    }

    /// The pace after a frame costing `frame_ms` every 10 ms from 0 to `until_ms`.
    fn paced(pace: &mut Pace, frame_ms: f32, from_ms: i64, until_ms: i64) {
        for now_ms in (from_ms..=until_ms).step_by(10) {
            pace.adapt(frame_ms, now_ms);
        }
    }

    #[test]
    fn the_pace_starts_at_the_target_and_holds_while_frames_fit() {
        let mut pace = Pace::new();
        assert_eq!(pace.interval_us, 16_666);
        paced(&mut pace, 10.0, 0, 10_000);
        assert_eq!(pace.interval_us, 16_666);
        assert!((pace.hz() - 60.0).abs() < 0.01);
    }

    #[test]
    fn frames_dearer_than_the_period_slow_the_pace_at_once_to_a_tenth_over_their_median() {
        let mut pace = Pace::new();
        paced(&mut pace, 20.0, 0, 1_990);
        assert_eq!(pace.interval_us, 16_666, "not before two seconds have passed");
        pace.adapt(20.0, 2_000);
        assert_eq!(pace.interval_us, 22_000);
        paced(&mut pace, 500.0, 2_010, 4_000);
        assert_eq!(pace.interval_us, 66_666, "never slower than 15 Hz");
    }

    #[test]
    fn cheap_frames_speed_the_pace_by_fifteen_percent_a_window_up_to_the_target() {
        let mut pace = Pace::new();
        paced(&mut pace, 60.0, 0, 2_000);
        assert_eq!(pace.interval_us, 66_000);
        paced(&mut pace, 40.0, 2_010, 4_010);
        assert_eq!(pace.interval_us, 56_100);
        paced(&mut pace, 1.0, 4_020, 30_000);
        assert_eq!(pace.interval_us, 16_666);
    }

    #[test]
    fn a_window_with_too_few_frames_changes_nothing() {
        let mut pace = Pace::new();
        for now_ms in [0, 1_000, 3_000, 5_000] {
            pace.adapt(40.0, now_ms);
        }
        assert_eq!(pace.interval_us, 16_666);
    }

    #[test]
    fn frames_the_host_dropped_do_not_change_the_camera_s_interval() {
        let mut schedule = Schedule::default();
        let mut read = Vec::new();
        for n in (0..400).filter(|n| n % 7 != 3) {
            if schedule.admit(1_000_000 + n * 16_667, 16_666) && n > 100 {
                read.push(n);
            }
        }
        assert!(read.windows(2).all(|w| w[1] - w[0] <= 2));
        assert_eq!(read.len(), (101..400).filter(|n| n % 7 != 3).count());
    }
}
