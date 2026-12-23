// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! ONNX Runtime is loaded once in a process: a later load from another library is refused and
//! names both, and the first library's path, however it is written, loads again. Its telemetry
//! is off, whatever the environment said.
//!
//!     HEADSHOT_ORT=<the ONNX Runtime shared library> HEADSHOT_MODELS=<dir> (default ../../models)
//!     cargo test -p headshot-ort --test environment -- --ignored

use std::path::PathBuf;

use headshot_ort::{Files, LandmarkSession, LoadError};

#[test]
#[ignore = "needs ONNX Runtime: set HEADSHOT_ORT"]
fn a_second_onnx_runtime_is_refused_by_name() {
    let models = std::env::var_os("HEADSHOT_MODELS").map_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../models"), PathBuf::from);
    let first = PathBuf::from(std::env::var_os("HEADSHOT_ORT").expect("HEADSHOT_ORT names the ONNX Runtime library"));
    std::env::set_var("ORT_DISABLE_TELEMETRY", "0");
    LandmarkSession::load(&Files { onnxruntime: first.clone(), models: models.clone() }).unwrap();
    assert_eq!(std::env::var("ORT_DISABLE_TELEMETRY").unwrap(), "1");
    // The same file through another spelling of its path.
    let again = first.parent().unwrap().join(".").join(first.file_name().unwrap());
    LandmarkSession::load(&Files { onnxruntime: again, models: models.clone() }).unwrap();
    let other = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(first.file_name().unwrap());
    std::fs::copy(&first, &other).unwrap();
    match LandmarkSession::load(&Files { onnxruntime: other.clone(), models }) {
        Err(LoadError::Runtime { path, message }) => {
            assert_eq!(path, other);
            assert!(message.contains(&first.display().to_string()), "{message}");
        }
        Err(e) => panic!("refused for another reason: {e}"),
        Ok(_) => panic!("a second ONNX Runtime was loaded"),
    }
}
