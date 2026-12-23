// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! data/camera-format-cases.json: the format choose_format picks from each list. Apps that
//! open their own camera hold their code to the same file.

use headshot::camera::{choose_format, Camera, Format};
use serde::Deserialize;

#[derive(Deserialize)]
struct Cases {
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    name: String,
    camera: Camera,
    formats: Vec<[f64; 3]>,
    chosen: Option<[f64; 3]>,
}

#[test]
fn each_list_gets_the_format_the_cases_name() {
    let cases: Cases = serde_json::from_str(include_str!("data/camera-format-cases.json")).expect("the cases parse");
    let mut failed = Vec::new();
    for case in &cases.cases {
        let formats: Vec<Format> = case.formats.iter().map(|&[w, h, fps]| Format { width: w as u32, height: h as u32, fps }).collect();
        let got = choose_format(&formats, case.camera).map(|i| [formats[i].width as f64, formats[i].height as f64, formats[i].fps]);
        if got != case.chosen {
            failed.push(format!("{}: chose {got:?}, the case says {:?}", case.name, case.chosen));
        }
    }
    assert!(failed.is_empty(), "{} of {} cases failed:\n{}", failed.len(), cases.cases.len(), failed.join("\n"));
}
