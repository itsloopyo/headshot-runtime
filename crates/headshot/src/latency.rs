// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! A tracker's running figures for its status: the frames it reads a second, and capture to
//! published pose, median and 95th percentile over the last frames.

/// Frames the percentiles are taken over.
const WINDOW: usize = 120;
/// Frames between one working out of the percentiles and the next.
const REFRESH_EVERY: usize = 30;

/// Frames read a second, counted over each second in turn.
#[derive(Default)]
pub(crate) struct ReadRate {
    frames: u32,
    t0_ns: Option<i64>,
    pub(crate) hz: f32,
}

impl ReadRate {
    /// Counts a frame read, at `now_ns` on the tracker's clock.
    pub(crate) fn count(&mut self, now_ns: i64) {
        // The first frame starts the clock, as the last of each second starts the next: each
        // second counts the frames after it.
        let Some(t0) = self.t0_ns else {
            self.t0_ns = Some(now_ns);
            return;
        };
        self.frames += 1;
        let elapsed = (now_ns - t0) as f32 / 1e9;
        if elapsed >= 1.0 {
            self.hz = self.frames as f32 / elapsed;
            self.frames = 0;
            self.t0_ns = Some(now_ns);
        }
    }
}

pub(crate) struct LatencyWindow {
    samples: Vec<f32>,
    next: usize,
    pub(crate) p50_ms: f32,
    pub(crate) p95_ms: f32,
}

impl LatencyWindow {
    pub(crate) fn new() -> LatencyWindow {
        LatencyWindow { samples: Vec::with_capacity(WINDOW), next: 0, p50_ms: 0.0, p95_ms: 0.0 }
    }

    pub(crate) fn record(&mut self, ms: f32) {
        if self.samples.len() < WINDOW {
            self.samples.push(ms);
        } else {
            self.samples[self.next] = ms;
        }
        self.next = (self.next + 1) % WINDOW;
        if self.next % REFRESH_EVERY == 0 || self.samples.len() == 1 {
            let mut window = [0.0f32; WINDOW];
            let sorted = &mut window[..self.samples.len()];
            sorted.copy_from_slice(&self.samples);
            sorted.sort_by(f32::total_cmp);
            self.p50_ms = sorted[sorted.len() / 2];
            self.p95_ms = sorted[(sorted.len() - 1) * 95 / 100];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_percentiles_come_from_the_first_frame_and_then_every_thirtieth() {
        let mut latency = LatencyWindow::new();
        latency.record(1.0);
        assert_eq!((latency.p50_ms, latency.p95_ms), (1.0, 1.0));
        for ms in 2..=29 {
            latency.record(ms as f32);
            assert_eq!((latency.p50_ms, latency.p95_ms), (1.0, 1.0), "after {ms} frames");
        }
        latency.record(30.0);
        assert_eq!((latency.p50_ms, latency.p95_ms), (16.0, 28.0));
    }

    #[test]
    fn the_read_rate_is_the_frames_counted_over_each_second_and_held_between() {
        let mut rate = ReadRate::default();
        for n in 0..30 {
            rate.count(n * 33_000_000);
        }
        assert_eq!(rate.hz, 0.0, "nothing until a second has passed");
        rate.count(1_000_000_000);
        assert_eq!(rate.hz, 30.0, "the frames after the first, as in every second after");
        rate.count(1_500_000_000);
        assert_eq!(rate.hz, 30.0);
        rate.count(2_000_000_000);
        assert_eq!(rate.hz, 2.0);
    }

    #[test]
    fn a_full_window_replaces_its_oldest_frames() {
        let mut latency = LatencyWindow::new();
        for ms in 1..=120 {
            latency.record(ms as f32);
        }
        assert_eq!((latency.p50_ms, latency.p95_ms), (61.0, 114.0));
        for _ in 0..30 {
            latency.record(1000.0);
        }
        assert_eq!((latency.p50_ms, latency.p95_ms), (91.0, 1000.0));
    }
}
