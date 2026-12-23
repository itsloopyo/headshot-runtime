// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! When the camera gives way to another tracker, and when it comes back.
//!
//! An app that sends the camera's poses over OpenTrack UDP (port 4242 by default), or that
//! listens there for another tracker's, gets two trackers' poses in turn if both run. Another
//! tracker sending takes precedence: the camera stops while it sends and starts again once it
//! has been quiet a while, as a phone or OpenTrack that pauses for a moment is not gone.
//!
//! The rule reads no socket and no clock. The host says when the camera started and when a
//! sender other than the camera was last heard, both in nanoseconds on its own clock, and
//! stops or starts the camera as [`GiveWay::step`] says.

/// A sender heard this recently is sending, and a running camera stops for it.
pub const LIVE_NS: i64 = 1_000_000_000;
/// How long the other tracker must be quiet before the camera comes back.
pub const GONE_NS: i64 = 10_000_000_000;
/// Packets heard this soon after the camera started are not taken for another tracker's: a
/// host that stamps a packet when it reads it can still have one waiting from the camera's
/// session before a restart, which sent from another address.
pub const SETTLE_NS: i64 = 500_000_000;

/// What the host does with the camera after one look.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    Nothing,
    /// Stop the camera: another tracker is sending.
    Stop,
    /// Start the camera that stopped for another tracker again: it has gone quiet.
    Resume,
}

/// Whether the camera has stopped for another tracker and is waiting to come back.
#[derive(Debug, Default, Clone)]
pub struct GiveWay {
    /// While the camera has given way, when the other tracker was last heard. Kept here, so a
    /// host whose listener forgets its senders (a port opened again) still waits for quiet.
    gave_way_to: Option<i64>,
}

impl GiveWay {
    /// One look at `now_ns`. `camera_since_ns` is when the running camera started, `None` while
    /// it is not running. `other_heard_ns` is when a sender other than the camera was last
    /// heard, `None` if none has been.
    ///
    /// [`Act::Resume`] is said once; a camera that fails to start then is the host's to retry
    /// or report.
    pub fn step(&mut self, now_ns: i64, camera_since_ns: Option<i64>, other_heard_ns: Option<i64>) -> Act {
        let heard = other_heard_ns.filter(|&at| camera_since_ns.is_none_or(|since| at > since + SETTLE_NS));
        match (camera_since_ns, self.gave_way_to) {
            (Some(_), _) => match heard {
                Some(at) if now_ns - at < LIVE_NS => {
                    self.gave_way_to = Some(at);
                    Act::Stop
                }
                _ => Act::Nothing,
            },
            (None, Some(last)) => {
                let last = heard.map_or(last, |at| at.max(last));
                if now_ns - last < GONE_NS {
                    self.gave_way_to = Some(last);
                    Act::Nothing
                } else {
                    self.gave_way_to = None;
                    Act::Resume
                }
            }
            (None, None) => Act::Nothing,
        }
    }

    /// The camera stopped for another tracker and has not come back yet.
    pub fn gave_way(&self) -> bool {
        self.gave_way_to.is_some()
    }

    /// Forgets that the camera gave way, so it does not come back by itself: for a camera
    /// stopped or started by the user meanwhile.
    pub fn forget(&mut self) {
        self.gave_way_to = None;
    }
}

/// Another tracker was heard within [`GONE_NS`]: a host that starts the camera by itself, with
/// no user asking, waits, so that it does not start the camera into a tracker that has only
/// paused.
pub fn other_sending_lately(now_ns: i64, other_heard_ns: Option<i64>) -> bool {
    other_heard_ns.is_some_and(|at| now_ns - at < GONE_NS)
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: i64 = 1_000_000_000;

    /// Steps once every half second from `from` to `until` seconds, returning the first act
    /// that is not Nothing and when, in seconds.
    fn run(g: &mut GiveWay, from: f64, until: f64, seen: impl Fn(i64) -> (Option<i64>, Option<i64>)) -> Option<(f64, Act)> {
        let mut t = from;
        while t <= until {
            let now = (t * S as f64) as i64;
            let (since, heard) = seen(now);
            let act = g.step(now, since, heard);
            if act != Act::Nothing {
                return Some((t, act));
            }
            t += 0.5;
        }
        None
    }

    #[test]
    fn a_camera_with_nothing_else_sending_runs_on() {
        let mut g = GiveWay::default();
        assert_eq!(run(&mut g, 0.0, 60.0, |_| (Some(0), None)), None);
    }

    #[test]
    fn another_tracker_sending_stops_the_camera_and_it_comes_back_ten_seconds_after_the_last_packet() {
        let mut g = GiveWay::default();
        let tobii = 4 * S;
        // The Tobii sends from 4 s to 20 s.
        let heard = |now: i64| (now >= tobii).then(|| now.min(20 * S));
        assert_eq!(run(&mut g, 0.0, 10.0, |now| (Some(0), heard(now))), Some((4.0, Act::Stop)));
        assert!(g.gave_way());
        assert_eq!(run(&mut g, 4.5, 29.5, |now| (None, heard(now))), None, "not back while it sends, nor while it pauses");
        assert_eq!(g.step(30 * S, None, heard(30 * S)), Act::Resume);
        assert!(!g.gave_way());
        assert_eq!(g.step(31 * S, None, heard(31 * S)), Act::Nothing, "resume is said once");
    }

    #[test]
    fn the_camera_back_gives_way_again_when_the_tracker_returns() {
        let mut g = GiveWay::default();
        assert_eq!(g.step(5 * S, Some(0), Some(5 * S)), Act::Stop);
        assert_eq!(g.step(16 * S, None, Some(5 * S)), Act::Resume);
        assert_eq!(g.step(20 * S, Some(17 * S), Some(5 * S)), Act::Nothing, "the old packet is from before the camera came back");
        assert_eq!(g.step(25 * S, Some(17 * S), Some(25 * S)), Act::Stop);
    }

    #[test]
    fn a_sender_last_heard_longer_ago_than_live_does_not_stop_the_camera() {
        let mut g = GiveWay::default();
        assert_eq!(g.step(10 * S, Some(0), Some(10 * S - LIVE_NS)), Act::Nothing);
        assert_eq!(g.step(10 * S, Some(0), Some(10 * S - LIVE_NS + 1)), Act::Stop);
    }

    #[test]
    fn packets_heard_just_after_the_camera_started_are_taken_for_its_own() {
        let mut g = GiveWay::default();
        let started = 10 * S;
        assert_eq!(g.step(started + SETTLE_NS, Some(started), Some(started + SETTLE_NS)), Act::Nothing);
        assert_eq!(g.step(started + SETTLE_NS + 1, Some(started), Some(started + SETTLE_NS + 1)), Act::Stop);
    }

    #[test]
    fn a_listener_that_forgets_its_senders_does_not_bring_the_camera_back_early() {
        let mut g = GiveWay::default();
        assert_eq!(g.step(5 * S, Some(0), Some(5 * S)), Act::Stop);
        assert_eq!(g.step(8 * S, None, Some(8 * S)), Act::Nothing);
        assert_eq!(run(&mut g, 9.0, 17.5, |_| (None, None)), None, "the port opened again and has heard nobody yet");
        assert_eq!(g.step(18 * S, None, None), Act::Resume, "ten seconds after the last packet it was told of");
    }

    #[test]
    fn a_camera_the_user_stopped_meanwhile_does_not_come_back() {
        let mut g = GiveWay::default();
        assert_eq!(g.step(5 * S, Some(0), Some(5 * S)), Act::Stop);
        g.forget();
        assert_eq!(run(&mut g, 6.0, 60.0, |_| (None, Some(5 * S))), None);
    }

    #[test]
    fn a_camera_that_never_ran_does_not_come_back() {
        let mut g = GiveWay::default();
        assert_eq!(run(&mut g, 0.0, 60.0, |now| (None, Some(now.min(5 * S)))), None);
    }

    #[test]
    fn a_tracker_heard_within_gone_keeps_a_host_from_starting_the_camera_by_itself() {
        assert!(!other_sending_lately(20 * S, None));
        assert!(other_sending_lately(20 * S, Some(10 * S + 1)));
        assert!(!other_sending_lately(20 * S, Some(10 * S)));
    }
}
