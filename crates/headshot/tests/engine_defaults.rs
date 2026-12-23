// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! The Godot, Unity and Unreal trackers' set-smoothing defaults, and the npm package README's example,
//! are the runtime's WEBCAM_SMOOTHING: each is a copy written out by hand in another language.

use headshot::output::WEBCAM_SMOOTHING;
use headshot::smoothing::Engine;

#[test]
fn the_engine_packages_and_the_readme_state_the_runtime_s_headlock_moves_and_after_headlock() {
    let (moves, after) = (WEBCAM_SMOOTHING.moves, WEBCAM_SMOOTHING.after_headlock);
    let filter = ["one-euro", "accela"].into_iter().find(|f| Engine::after_headlock_from_name(Some(f)) == Ok(WEBCAM_SMOOTHING.after_engine)).expect("the filter after Headlock has a name");
    for (file, source, copy) in [
        ("engines/godot/src/headshot_session.cpp", include_str!("../../../engines/godot/src/headshot_session.cpp"), format!("&HeadshotSession::set_smoothing, DEFVAL({moves:?}), DEFVAL({after:?}), DEFVAL(String())")),
        (
            "engines/unity/com.itsloopyo.headshot/Runtime/HeadshotSession.cs",
            include_str!("../../../engines/unity/com.itsloopyo.headshot/Runtime/HeadshotSession.cs"),
            format!("double headlockMoves = {moves:?}, double afterHeadlock = {after:?},"),
        ),
        (
            "engines/unreal/Headshot/Source/Headshot/Public/HeadshotSession.h",
            include_str!("../../../engines/unreal/Headshot/Source/Headshot/Public/HeadshotSession.h"),
            format!("double HeadlockMoves = {moves:?}, double AfterHeadlock = {after:?},"),
        ),
        ("packages/headshot/README.md", include_str!("../../../packages/headshot/README.md"), format!("amount: {:?}, headlockMoves: {moves:?}, afterHeadlock: {after:?}, afterHeadlockFilter: '{filter}' }}", WEBCAM_SMOOTHING.knob)),
    ] {
        assert!(source.contains(&copy), "{file} does not say {copy:?}");
    }
}

/// The Godot, Unity and Unreal trackers' inspector starts for the field of view and the camera's
/// tilt: one found from the camera, which 0 asks of the engine library, and camera_tilt::MEASURED_BY_DEFAULT.
#[test]
fn the_engine_trackers_start_finding_the_field_of_view_and_at_the_runtime_s_camera_tilt() {
    let tilt = headshot::camera_tilt::MEASURED_BY_DEFAULT;
    for (file, source, copies) in [
        (
            "engines/godot/project/addons/headshot/headshot_tracker.gd",
            include_str!("../../../engines/godot/project/addons/headshot/headshot_tracker.gd"),
            [String::from("var fov_deg := 0.0:"), format!("var camera_tilt := {tilt}\n")],
        ),
        (
            "engines/unity/com.itsloopyo.headshot/Runtime/HeadshotTracker.cs",
            include_str!("../../../engines/unity/com.itsloopyo.headshot/Runtime/HeadshotTracker.cs"),
            [String::from("float fovDeg = 0;"), format!("public bool cameraTilt = {tilt};")],
        ),
        (
            "engines/unreal/Headshot/Source/Headshot/Public/HeadshotSubsystem.h",
            include_str!("../../../engines/unreal/Headshot/Source/Headshot/Public/HeadshotSubsystem.h"),
            [String::from("float FovDeg = 0;"), format!("bool bCameraTilt = {tilt};")],
        ),
    ] {
        for copy in copies {
            assert!(source.contains(&copy), "{file} does not say {copy:?}");
        }
    }
}
