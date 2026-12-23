// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! A camera's diagonal field of view where the app has not given it: the one its maker lists,
//! known by its USB ids, or else the one measured from its picture ([`crate::camera_tilt`])
//! taken together with a usual webcam's.
//!
//! The tracker builds depth from the head's size in the picture and the field of view, and
//! sideways and vertical position from the size alone, so a wrong field of view stretches or
//! squashes depth against the other two.

use crate::camera_tilt::CameraTilt;
use crate::pose::Pose;
use crate::quat;

/// A usual webcam's diagonal field of view, in degrees, for a camera nothing is known of: the
/// mean of the half angle's tangent's logarithm over the products of [`listed_fov`]'s table.
pub const DEFAULT_FOV_DEG: f64 = 72.0;
/// The spread of that logarithm over the same products.
const LOG_TAN_SD: f64 = 0.19;

fn log_tan(fov_deg: f64) -> f64 {
    (fov_deg.to_radians() / 2.0).tan().ln()
}

/// The field of view to track at, from one measured: the mean of the measurement and
/// [`DEFAULT_FOV_DEG`], each weighted by the inverse of its spread's square. The measurement
/// alone reads some rooms far too narrow, with a spread to match. (On 501 measurements of three
/// frames, from 42 recordings by a phone, a Kinect and a LifeCam Studio at 75 to 85 degrees and
/// crops of them down to 53, the depth this gives was off by 10% at the median and 23% at the
/// 90th percentile; the measurement alone gives 19% and 48%, and a fixed 56 degrees 17% and 46%.)
pub fn fov_from_measured(measured: &CameraTilt) -> f64 {
    let (measure, usual) = (measured.log_focal_sd.powi(-2), LOG_TAN_SD.powi(-2));
    let mean = (measure * log_tan(measured.fov_deg) + usual * log_tan(DEFAULT_FOV_DEG)) / (measure + usual);
    (2.0 * mean.exp().atan()).to_degrees()
}

/// `pose`, as the tracker recovers it with the camera's diagonal field of view at `from_deg`, as
/// it would at `to_deg`. Depth is recovered from the field of view, and sideways and vertical
/// position without it; and the head's rotation is read against the camera's ray to the head,
/// which moves with the depth. (The pose's angles are left as they are.)
pub(crate) fn pose_at_fov(pose: &Pose, from_deg: f64, to_deg: f64) -> Pose {
    let half_tan = |deg: f64| (deg.to_radians() / 2.0).tan();
    let z = pose.z * half_tan(from_deg) / half_tan(to_deg);
    let ray = |z: f64| quat::rotation_from_two_vectors([0.0, 0.0, 1.0], [pose.x as f32, pose.y as f32, z as f32]);
    Pose { z, quat: (ray(z) * ray(pose.z).inverse() * pose.quat).normalize(), ..*pose }
}

/// A camera's listed diagonal field of view.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct ListedFov {
    pub product: &'static str,
    pub fov_deg: f64,
}

/// (vendor id, product id, product, diagonal field of view, where the field of view is listed).
/// The USB ids are from http://www.linux-usb.org/usb.ids (2026.06.26) unless a row says
/// otherwise. Only a camera whose maker states one fixed diagonal is here: a selectable one
/// (Logitech Brio, Razer Kiyo Pro, Anker PowerConf C200), one whose figure is not called
/// diagonal (Logitech C925e, Razer Kiyo) and one the maker's own pages disagree on (Logitech
/// C270 at 55 or 60, C615 at 74 or 78) are left to the player's setting. The figure is taken as
/// the diagonal of the picture the camera gives; a camera that crops a narrower picture than
/// the one its maker measured is not corrected for.
const LISTED: &[(u16, u16, &str, f64, &str)] = &[
    // Microsoft's datasheets, as Farnell and Newegg keep them.
    (0x045e, 0x0772, "Microsoft LifeCam Studio", 75.0, "https://www.farnell.com/datasheets/3680339.pdf"),
    (0x045e, 0x075d, "Microsoft LifeCam Cinema", 73.0, "https://www.farnell.com/datasheets/3684415.pdf"),
    (0x045e, 0x0779, "Microsoft LifeCam HD-3000", 68.5, "https://www.farnell.com/datasheets/1728895.pdf"),
    (0x045e, 0x0810, "Microsoft LifeCam HD-3000", 68.5, "https://www.farnell.com/datasheets/1728895.pdf"),
    (0x045e, 0x0728, "Microsoft LifeCam VX-5000", 55.0, "https://images10.newegg.com/Manufacturer-Brochure/Manufacturer_Brochure_26-105-217.pdf"),
    // Logitech gives the C920's and C922's horizontal and vertical too (70.42 by 43.3), which
    // make 78 across a 16:9 picture.
    (0x046d, 0x082d, "Logitech C920", 78.0, "https://support.logi.com/hc/en-us/articles/360023307294-C920-Technical-Specifications"),
    (0x046d, 0x0892, "Logitech C920", 78.0, "https://support.logi.com/hc/en-us/articles/360023307294-C920-Technical-Specifications"),
    (0x046d, 0x08e5, "Logitech C920", 78.0, "https://support.logi.com/hc/en-us/articles/360023307294-C920-Technical-Specifications"),
    (0x046d, 0x085c, "Logitech C922 Pro Stream", 78.0, "https://support.logi.com/hc/en-us/articles/17368770389655-C922-Pro-Stream-Webcam-Technical-Specifications"),
    (0x046d, 0x0843, "Logitech C930e", 90.0, "https://logitech.com/content/dam/logitech/en/video-collaboration/pdf/c930e-datasheet.pdf"),
    (0x046d, 0x081b, "Logitech C310", 60.0, "https://www.logitech.com/en-us/products/webcams/c310-hd-webcam.960-000585.html"),
    // 75 is the StreamCam's diagonal across a 16:9 picture; its headline 78 is not.
    (0x046d, 0x0893, "Logitech StreamCam", 75.0, "https://support.logi.com/hc/en-us/articles/360042528854-StreamCam-Technical-Specifications"),
    // USB id from https://linux-hardware.org/?id=usb:046d-094c (not in usb.ids).
    (0x046d, 0x094c, "Logitech Brio 100", 58.0, "https://docs.rs-online.com/d84b/A700000015333858.pdf"),
    // USB id from https://linux-hardware.org/?id=usb:0fd9-0078 (not in usb.ids).
    (0x0fd9, 0x0078, "Elgato Facecam", 82.0, "https://help.elgato.com/hc/en-us/articles/4404226510733-Elgato-Facecam-Technical-Specifications"),
];

/// The USB vendor and product ids in a camera's name or id: `vid_XXXX&pid_XXXX`, as a Media
/// Foundation symbolic link carries them, or `(XXXX:XXXX)` at the end, as Chrome's camera labels
/// do.
fn usb_ids(camera: &str) -> Option<(u16, u16)> {
    let camera = camera.to_ascii_lowercase();
    let hex = |s: Option<&str>| s.filter(|s| s.bytes().all(|b| b.is_ascii_hexdigit())).and_then(|s| u16::from_str_radix(s, 16).ok());
    let after = |key: &str| {
        let at = camera.find(key)? + key.len();
        hex(camera.get(at..at + 4))
    };
    if let (Some(vid), Some(pid)) = (after("vid_"), after("pid_")) {
        return Some((vid, pid));
    }
    let (vid, pid) = camera.strip_suffix(')')?.rsplit_once('(')?.1.split_once(':')?;
    Some((hex(Some(vid).filter(|s| s.len() == 4))?, hex(Some(pid).filter(|s| s.len() == 4))?))
}

/// The listed field of view of the camera with this id or label. None for a camera not listed,
/// or one whose id and label do not carry its USB ids.
pub fn listed_fov(camera: &str) -> Option<ListedFov> {
    let (vid, pid) = usb_ids(camera)?;
    LISTED.iter().find(|r| r.0 == vid && r.1 == pid).map(|r| ListedFov { product: r.2, fov_deg: r.3 })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn measured(fov_deg: f64, log_focal_sd: f64) -> CameraTilt {
        CameraTilt { up: [0.0, -1.0, 0.0], roll_deg: 0.0, pitch_deg: 0.0, fov_deg, roll_sd_deg: 1.0, pitch_sd_deg: 1.0, log_focal_sd }
    }

    #[test]
    fn a_sure_measurement_is_taken_and_an_unsure_one_leaves_a_usual_webcams() {
        assert!((fov_from_measured(&measured(90.0, 0.01)) - 90.0).abs() < 0.2);
        assert!((fov_from_measured(&measured(30.0, 5.0)) - DEFAULT_FOV_DEG).abs() < 0.2);
        let between = fov_from_measured(&measured(60.0, LOG_TAN_SD));
        assert!((log_tan(between) - (log_tan(60.0) + log_tan(DEFAULT_FOV_DEG)) / 2.0).abs() < 1e-9, "as sure as the usual: half way, {between}");
    }

    #[test]
    fn the_usual_webcam_is_the_listed_ones_mean_and_spread() {
        let mut products: Vec<(&str, f64)> = LISTED.iter().map(|r| (r.2, r.3)).collect();
        products.dedup_by_key(|p| p.0);
        let logs: Vec<f64> = products.iter().map(|p| log_tan(p.1)).collect();
        let n = logs.len() as f64;
        let mean = logs.iter().sum::<f64>() / n;
        let sd = (logs.iter().map(|l| (l - mean).powi(2)).sum::<f64>() / n).sqrt();
        assert!(((2.0 * mean.exp().atan()).to_degrees() - DEFAULT_FOV_DEG).abs() < 0.5, "{}", (2.0 * mean.exp().atan()).to_degrees());
        assert!((sd - LOG_TAN_SD).abs() < 0.005, "{sd}");
    }

    #[test]
    fn a_camera_is_found_by_its_windows_link_and_by_its_browser_label() {
        let studio = Some(ListedFov { product: "Microsoft LifeCam Studio", fov_deg: 75.0 });
        let link = r"\\?\usb#vid_045e&pid_0772&mi_00#b&35047469&0&0000#{e5323777-f976-4f5b-9b55-b94699c46e44}\global";
        assert_eq!(listed_fov(link), studio);
        assert_eq!(listed_fov(&link.to_ascii_uppercase()), studio);
        assert_eq!(listed_fov("Microsoft\u{ae} LifeCam Studio(TM) (045e:0772)"), studio);
    }

    #[test]
    fn a_camera_not_listed_or_with_no_usb_ids_has_none() {
        for camera in [
            r"\\?\usb#vid_ffff&pid_0001&mi_00#x\global",
            r"\\?\root#camera#0000#{e5323777-f976-4f5b-9b55-b94699c46e44}\global",
            r"\\?\usb#vid_045e&pid_07",
            "FaceTime HD Camera",
            "Integrated Camera (ffff:0001)",
            "Camera (45e:772)",
            "Cam\u{e9}ra (+45e:0772)",
            "",
        ] {
            assert_eq!(listed_fov(camera), None, "{camera}");
        }
    }

    #[test]
    fn every_listed_camera_is_listed_once_with_a_source() {
        for (i, a) in LISTED.iter().enumerate() {
            assert!(LISTED[i + 1..].iter().all(|b| (b.0, b.1) != (a.0, a.1)), "{:04x}:{:04x} is listed twice", a.0, a.1);
            assert!(a.4.starts_with("https://"), "{} has no source", a.2);
            assert!((30.0..=120.0).contains(&a.3), "{} is listed at {}", a.2, a.3);
        }
    }
}
