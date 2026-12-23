// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! FrameNets::pose splits a batch between its nets and puts every read back in its own place.
//!
//!     HEADSHOT_ORT=<the ONNX Runtime shared library> HEADSHOT_MODELS=<dir> (default ../../models)
//!     cargo test -p headshot-ort --release --test frame_nets -- --ignored

use std::path::PathBuf;

use headshot::nets::{PoseNets, PoseRead};
use headshot::preprocess::INPUT;
use headshot_ort::{block_on, Files, FrameNets};

#[test]
#[ignore = "needs ONNX Runtime: set HEADSHOT_ORT"]
fn each_read_of_a_batch_is_its_own_inputs_read_alone() {
    let models = std::env::var_os("HEADSHOT_MODELS").map_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../models"), PathBuf::from);
    let files = Files { onnxruntime: std::env::var_os("HEADSHOT_ORT").expect("HEADSHOT_ORT names the ONNX Runtime library").into(), models };
    let mut nets = FrameNets::load(&files).unwrap();
    let inputs: Vec<Vec<f32>> = (0..7u32).map(|k| (0..(INPUT * INPUT) as u32).map(|p| ((p * (2 * k + 3) + 17 * k) % 255) as f32 / 127.5 - 1.0).collect()).collect();
    let alone: Vec<_> = inputs.iter().map(|input| block_on(nets.pose(&[input.as_slice()])).unwrap()[0]).collect();
    let close = |a: &PoseRead, b: &PoseRead| a.pos_size.iter().zip(b.pos_size).chain(a.quat.iter().zip(b.quat)).all(|(x, y)| (x - y).abs() < 1e-4);
    for j in 0..alone.len() {
        for k in j + 1..alone.len() {
            assert!(!close(&alone[j], &alone[k]), "inputs {j} and {k} read alike, so a swapped read would pass");
        }
    }
    for n in 1..=inputs.len() {
        let batch: Vec<&[f32]> = inputs[..n].iter().map(Vec::as_slice).collect();
        let reads = block_on(nets.pose(&batch)).unwrap();
        assert_eq!(reads.len(), n);
        for (k, (read, want)) in reads.iter().zip(&alone).enumerate() {
            assert!(close(read, want), "a batch of {n}, read {k}: {read:?} against {want:?} alone");
        }
    }
}
