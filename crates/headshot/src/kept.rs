// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! A centre written out for an app to keep between sessions, and read back: the string the
//! browser package and the native tracker hand out as `kept`.

use serde::{Deserialize, Serialize};

use crate::calibration::Centre;
use crate::publisher::check_fov;

/// A centre as the app keeps it, with the field of view its position is on. A kept centre
/// of another version is refused, not read.
#[derive(Serialize, Deserialize)]
struct Kept {
    version: u32,
    fov_deg: f64,
    centre: Centre,
}
/// A centre read as the camera's own view of the head. (Versions 1 and 2 were the same two with
/// positions for a head of 200 mm, not [`crate::tracker`]'s 206.7.)
const KEPT_VERSION: u32 = 3;
/// A centre levelled by the camera's up ([`Centre::levelled`]). A version of its
/// own, as it would be read unlevelled without.
const KEPT_VERSION_LEVEL: u32 = 4;

/// `centre`, taken at a field of view of `fov_deg`, as a string to keep.
pub fn write_kept(centre: &Centre, fov_deg: f64) -> String {
    let version = if centre.is_level() { KEPT_VERSION_LEVEL } else { KEPT_VERSION };
    serde_json::to_string(&Kept { version, fov_deg, centre: centre.clone() }).expect("a centre is plain numbers")
}

/// The centre in a kept centre, if it is of a version this tracker reads and was taken at
/// `fov_deg`.
pub fn read_kept(kept: &str, fov_deg: f64) -> Result<Centre, String> {
    let (centre, kept_deg) = read_kept_at_any_fov(kept)?;
    if kept_deg != fov_deg {
        return Err(format!("a centre kept at a field of view of {kept_deg} degrees, given to a tracker at {fov_deg}"));
    }
    Ok(centre)
}

/// The centre in a kept centre, if it is of a version this tracker reads, and the field of view
/// it was taken at, in degrees.
pub fn read_kept_at_any_fov(kept: &str) -> Result<(Centre, f64), String> {
    let version = serde_json::from_str::<serde_json::Value>(kept)
        .map_err(|e| format!("a kept centre that is not JSON: {e}"))?
        .get("version")
        .and_then(serde_json::Value::as_u64);
    if version != Some(u64::from(KEPT_VERSION)) && version != Some(u64::from(KEPT_VERSION_LEVEL)) {
        let version = version.map_or_else(|| String::from("none"), |v| v.to_string());
        return Err(format!("a kept centre of version {version}: this tracker reads versions {KEPT_VERSION} and {KEPT_VERSION_LEVEL}"));
    }
    let kept: Kept = serde_json::from_str(kept).map_err(|e| format!("a kept centre that could not be read: {e}"))?;
    if kept.centre.is_level() != (kept.version == KEPT_VERSION_LEVEL) {
        return Err(format!("a kept centre of version {} that is {}levelled", kept.version, if kept.centre.is_level() { "" } else { "not " }));
    }
    check_fov(kept.fov_deg)?;
    if let Some(why) = kept.centre.unsound() {
        return Err(format!("a kept centre that is not one a tracker took: {why}"));
    }
    Ok((kept.centre, kept.fov_deg))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calibration::{Calibration, Tick};
    use crate::pose::Pose;
    use crate::quat::from_euler_yxz;
    use crate::tracker::DEFAULT_FOV_DEG;

    fn centre() -> Centre {
        let mut c = Calibration::new(None);
        c.press(0);
        let raw = Pose { x: 4.0, y: -9.0, z: 55.0, quat: from_euler_yxz(40.0, 30.0, 0.0), ..Pose::ZERO }.with_euler_from_quat();
        assert_eq!(c.tick(Some(&raw), 0), Tick::Recentered);
        c.centre().cloned().expect("taken")
    }

    #[test]
    fn a_kept_centre_reads_back_at_the_field_of_view_it_was_taken_at() {
        for fov in [DEFAULT_FOV_DEG, 61.3, 0.1 + 0.2] {
            assert_eq!(read_kept(&write_kept(&centre(), fov), fov), Ok(centre()), "at {fov} degrees");
        }
    }

    #[test]
    fn a_kept_centre_at_another_field_of_view_is_refused() {
        let err = read_kept(&write_kept(&centre(), 56.0), 70.0).unwrap_err();
        assert!(err.contains("56") && err.contains("70"), "{err}");
    }

    #[test]
    fn a_levelled_centre_is_kept_as_version_4_and_reads_back() {
        let level = centre().levelled([0.3, -0.9, 0.2].map(|v: f64| v / (0.3f64 * 0.3 + 0.81 + 0.04).sqrt()));
        let kept = write_kept(&level, 56.0);
        assert!(kept.starts_with("{\"version\":4,"), "{kept}");
        assert_eq!(read_kept(&kept, 56.0), Ok(level));
        assert!(write_kept(&centre(), 56.0).starts_with("{\"version\":3,"), "a centre not levelled has the other version");
    }

    #[test]
    fn a_kept_centre_of_another_version_or_no_json_is_refused() {
        let other = write_kept(&centre(), 56.0).replace("\"version\":3", "\"version\":1");
        assert!(read_kept(&other, 56.0).unwrap_err().contains("version 1"), "one for a head of 200 mm");
        let unlevelled_four = write_kept(&centre(), 56.0).replace("\"version\":3", "\"version\":4");
        assert!(read_kept(&unlevelled_four, 56.0).unwrap_err().contains("not levelled"));
        assert!(read_kept("{}", 56.0).unwrap_err().contains("version none"));
        assert!(read_kept("nope", 56.0).unwrap_err().contains("not JSON"));
        assert!(read_kept("{\"version\":3,\"fov_deg\":56.0}", 56.0).unwrap_err().contains("could not be read"));
    }

    /// A kept centre is an app's stored string: one changed or corrupted in storage is refused, not turned into
    /// nonsense on every pose.
    #[test]
    fn a_kept_centre_that_no_tracker_could_have_taken_is_refused() {
        let good: serde_json::Value = serde_json::from_str(&write_kept(&centre(), 56.0)).unwrap();
        let changed = |path: &[&str], v: serde_json::Value| {
            let mut kept = good.clone();
            let mut at = &mut kept["centre"];
            for key in path {
                at = if let Ok(i) = key.parse::<usize>() { &mut at[i] } else { &mut at[*key] };
            }
            *at = v;
            read_kept(&kept.to_string(), 56.0)
        };
        assert!(changed(&["mounting", "w"], serde_json::json!(1e39)).unwrap_err().contains("out of range"), "an f32 that would be infinite");
        assert!(changed(&["position", "0"], serde_json::json!(-31.5)).is_ok(), "any position a head could have is one");
        assert!(changed(&["position", "2"], serde_json::json!(1e308)).unwrap_err().contains("from the camera"), "one that makes poses infinite is not");
        assert!(changed(&["mounting"], serde_json::json!({ "w": 0.0, "x": 0.0, "y": 0.0, "z": 0.0 })).unwrap_err().contains("length of 0"));
        assert!(changed(&["turn", "1", "1"], serde_json::json!(5.0)).unwrap_err().contains("not a rotation"));
        assert!(changed(&["turn", "0"], serde_json::json!([0.0, 0.0, 0.0])).unwrap_err().contains("not a rotation"));
        let row = good["centre"]["turn"][2].as_array().unwrap().iter().map(|v| -v.as_f64().unwrap()).collect::<Vec<_>>();
        assert!(changed(&["turn", "2"], serde_json::json!(row)).unwrap_err().contains("not a rotation"), "a mirror image");
        assert_eq!(read_kept(&good.to_string(), 56.0), Ok(centre()), "the centre as written still reads");
    }
}
