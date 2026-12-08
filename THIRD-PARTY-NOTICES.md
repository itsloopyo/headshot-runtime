# Third-Party Notices

headshot-runtime's own code is MIT licensed, copyright itsloopyo; see `LICENSE`. The Headshot
models in `models/headshot` are itsloopyo's own, under the Headshot Model Licence in
`models/headshot/LICENSE`. The camera tilt net in `models/geocalib` is not one of them: it is
GeoCalib's, under CC BY 4.0 in `models/geocalib/LICENSE`. It bundles, compiles in, ports from or
credits the third-party work listed below. Each remains the property of its authors and is used
under its own licence.

## What ships

| Component | Version | Licence | How it ships |
|-----------|---------|---------|--------------|
| Headshot models | see below | Headshot Model Licence, copyright itsloopyo | `models/headshot` in this repository; the npm package's `dist/assets/models/headshot`, with that `LICENSE` beside them |
| GeoCalib pinhole weights, changed (ONNX, int8 weights) | release v1.0 | CC BY 4.0, copyright 2024 ETH Zurich | `models/geocalib/geocalib-pinhole-int8w.onnx` in this repository, with `models/geocalib/LICENSE` beside it, which credits its authors and says what was changed; the npm package's `dist/assets/models/geocalib`, with that `LICENSE` beside it |
| ONNX Runtime Web (`onnxruntime-web`) | 1.31.1 | MIT | `ort.webgpu.min.mjs` and the `ort-wasm-simd-threaded.asyncify` module and WebAssembly in the npm package's `dist/assets/ort` (the module changed at build time to cap its memory at 512 MB in place of 4 GB), with Microsoft's `LICENSE` and `ThirdPartyNotices.txt` from the v1.31.1 tag beside them |
| Rust crates | as locked in `Cargo.lock` | each its own | Compiled into `headshot_wasm_bg.wasm`; each crate's licence files are in the npm package's `dist/assets/licenses/rust`, gathered at build time by `tools/crate-licenses.sh` |
| Rust standard library | the toolchain in `docker/rust.Dockerfile` | MIT OR Apache-2.0 | Compiled into `headshot_wasm_bg.wasm`, `headshot_posenet_relaxed.wasm` and `headshot_posenet_simd.wasm`; its copyright file is `dist/assets/licenses/rust/RUST-STANDARD-LIBRARY-COPYRIGHT.html` |

The native crate, `headshot-ort`, loads ONNX Runtime from a shared library the host
application provides; no ONNX Runtime binary is in this repository.

A package built with the native tracker (`pixi run native`) also contains, in `dist/host`, for
each system it was built for:

| Component | Version | Licence | Where it is |
|-----------|---------|---------|-------------|
| ONNX Runtime | 1.32.0 | MIT | Its shared library, in the system's folder, with `onnxruntime.LICENSE` and `onnxruntime.ThirdPartyNotices.txt` beside it. On Windows it is built from the source of the commit the NuGet package `Microsoft.ML.OnnxRuntime` 1.32.0 names, with the C runtime and the libraries it builds with (listed in its ThirdPartyNotices) linked in (`tools/build_onnxruntime.py`), and the two files come from that source. Elsewhere it is from that NuGet package (fetched and checked against a digest by `tools/fetch_onnxruntime.py`), and so are the two files |
| Rust crates | as locked in `Cargo.lock` | each its own | Compiled into `headshot-tracker`; each crate's licence files are in the system's folder under `licenses/rust`, gathered at build time by `tools/native_bundle.py` |
| Rust standard library | `rust` in `pixi.toml` | MIT OR Apache-2.0 | Compiled into `headshot-tracker`; its copyright file is `licenses/rust/RUST-STANDARD-LIBRARY-COPYRIGHT.html` in the system's folder |
| headshot-vision (`darwin-arm64` only, from `pixi run vision`) | this repository | MIT, ISC for the opentrack ports, Apache-2.0 for the GeoCalib parts of `camera_tilt.rs` and MIT (USC Institute for Creative Technologies) for the ICT-FaceKit points, below | The program in the system's folder: `vision/` linked with `headshot-ffi` and the `headshot` crate, whose crates' licences are among those in `licenses/rust`; `LICENSE` and this file are at the top of `dist` |
| GeoCalib pinhole weights, changed | release v1.0 | CC BY 4.0, copyright 2024 ETH Zurich | `dist/host/models/geocalib`, with its `LICENSE` beside it; on `darwin-arm64`, also the Core ML programs made from it for `headshot-vision` (`geocalib-pinhole-544x320.mlpackage`, `geocalib-pinhole-416x320.mlpackage`, written by `tools/coreml_models.py`) in `geocalib` in the system's folder, with the same `LICENSE` beside them |
| Headshot models | see below | Headshot Model Licence, copyright itsloopyo | `dist/host/models/headshot`, with its `LICENSE` beside them; on `darwin-arm64`, also the Core ML nets made from them (`pose-c5-b4.mlpackage`, `pose-c5-b1.mlpackage`, `head-localizer.mlpackage`, `head-landmarks.mlpackage`, written by `tools/coreml_models.py`) in `headshot` in the system's folder, with the same `LICENSE` beside them |

The Godot addon, the Unity package, the Unreal plugin and the C library package (`godot-addon`,
`unity-package`, `unreal-plugin` and `c-library` in `pixi.toml`) each contain, for each system they
were built for, the following. Their licences folder is `licenses` in the addon and the C library
package, `Licenses~` in the Unity package and `Licenses` in the plugin.

| Component | Version | Licence | Where it is |
|-----------|---------|---------|-------------|
| headshot-runtime's code (`headshot-engine`, `headshot-host`, `headshot-ort` and the `headshot` crate), with the opentrack ports and the GeoCalib code below | this repository | MIT, ISC for the opentrack ports, and Apache-2.0 for the GeoCalib parts of `camera_tilt.rs` | Compiled into the `headshot_engine` library; `LICENSE` and this file are in the licences folder |
| ONNX Runtime | 1.32.0, the same build as the native tracker's above | MIT | Its shared library beside the `headshot_engine` library, with `onnxruntime.LICENSE` and `onnxruntime.ThirdPartyNotices.txt` in the licences folder |
| Rust crates | as locked in `Cargo.lock` | each its own | Compiled into the `headshot_engine` library; each crate's licence files are in the licences folder under `rust`, gathered at build time by `tools/native_bundle.py` |
| Rust standard library | `rust` in `pixi.toml` | MIT OR Apache-2.0 | Compiled into the `headshot_engine` library; its copyright file is `rust/RUST-STANDARD-LIBRARY-COPYRIGHT.html` in the licences folder |
| godot-cpp (the Godot addon only) | commit `fbbf9ec` (`godot-4.3-stable`), pinned in `tools/godot_addon.py` | MIT, copyright Godot Engine contributors | Compiled into the `headshot_godot` library; its licence is `godot-cpp.LICENSE.md` in the licences folder |
| GeoCalib pinhole weights, changed | release v1.0 | CC BY 4.0, copyright 2024 ETH Zurich | `models/geocalib` in the addon and the C library package, `Runtime/Resources/Headshot/geocalib` in the Unity package (the licence as `LICENSE.txt`) and `Models/geocalib` in the plugin, each with its licence beside it, and a copy of that licence, `geocalib.LICENSE`, in the licences folder |
| Headshot models | see below | Headshot Model Licence, copyright itsloopyo | `models/headshot` in the addon and the C library package, `Runtime/Resources/Headshot/headshot` in the Unity package (as `.bytes` files, the licence as `LICENSE.txt`) and `Models/headshot` in the plugin, each with its licence beside them, and a copy of that licence, `headshot.LICENSE`, in the licences folder |

The iOS engine library (`pixi run -e native ios-engine-lib`, into `target/ios-engine/headshot`) contains:

| Component | Version | Licence | Where it is |
|-----------|---------|---------|-------------|
| headshot-runtime's code (`headshot-engine`, `headshot-host`, `headshot-ort` and the `headshot` crate), with the opentrack ports and the GeoCalib code below | this repository | MIT, ISC for the opentrack ports, and Apache-2.0 for the GeoCalib parts of `camera_tilt.rs` | Compiled into `HeadshotEngine.framework`; `LICENSE` and this file are in `licenses` |
| Rust crates | as locked in `Cargo.lock` | each its own | Compiled into `HeadshotEngine.framework`; each crate's licence files are in `licenses/rust`, gathered at build time by `tools/native_bundle.py` |
| Rust standard library | `rust-std-aarch64-apple-ios` in `pixi.toml` | MIT OR Apache-2.0 | Compiled into `HeadshotEngine.framework`; its copyright file is `licenses/rust/RUST-STANDARD-LIBRARY-COPYRIGHT.html` |
| GeoCalib pinhole weights, changed | release v1.0 | CC BY 4.0, copyright 2024 ETH Zurich | The Core ML programs made from it by `tools/coreml_models.py` in `nets/geocalib`, with its `LICENSE` beside them, and a copy of that licence, `geocalib.LICENSE`, in `licenses` |
| Headshot models | see below | Headshot Model Licence, copyright itsloopyo | The Core ML nets made from them by `tools/coreml_models.py` in `nets/headshot`, with their `LICENSE` beside them, and a copy of that licence, `headshot.LICENSE`, in `licenses` |

An iOS static library built from this repository (`pixi run ios-lib`, then
`ios-xcframework`) contains `headshot-ffi` and the `headshot` crate:

| Component | Version | Licence | Where it is |
|-----------|---------|---------|-------------|
| headshot-runtime's code, with the opentrack ports, the GeoCalib code and the ICT-FaceKit points below | this repository | MIT, ISC for the opentrack ports, Apache-2.0 for the GeoCalib parts of `camera_tilt.rs`, and MIT (USC Institute for Creative Technologies) for the ICT-FaceKit points | Compiled into `libheadshot_ffi.a`; `ios-lib` copies `LICENSE` and this file into `swift/HeadshotARKit/build` |
| Rust crates | as locked in `Cargo.lock` | each its own | Compiled into `libheadshot_ffi.a`; each crate's licence files are in `swift/HeadshotARKit/build/licenses/rust`, gathered at build time by `tools/crate-licenses.sh` |
| Rust standard library | the toolchain in `docker/rust.Dockerfile` | MIT OR Apache-2.0 | Compiled into `libheadshot_ffi.a`; its copyright file is `swift/HeadshotARKit/build/licenses/rust/RUST-STANDARD-LIBRARY-COPYRIGHT.html` |

An Android library built from this repository (`pixi run android-lib`) contains `headshot-jni`,
`headshot-ort` and the `headshot` crate, for each ABI it is built for:

| Component | Version | Licence | Where it is |
|-----------|---------|---------|-------------|
| headshot-runtime's code, with the opentrack ports and the GeoCalib code below | this repository | MIT, ISC for the opentrack ports, and Apache-2.0 for the GeoCalib parts of `camera_tilt.rs` | Compiled into `libheadshot_jni.so`; `android-lib` copies `LICENSE` and this file into `android/build` |
| Rust crates | as locked in `Cargo.lock` | each its own | Compiled into `libheadshot_jni.so`; each crate's licence files are in `android/build/licenses/rust`, gathered at build time by `tools/crate-licenses.sh` |
| Rust standard library | the toolchain in `docker/android.Dockerfile` | MIT OR Apache-2.0 | Compiled into `libheadshot_jni.so`; its copyright file is `android/build/licenses/rust/RUST-STANDARD-LIBRARY-COPYRIGHT.html` |

The library runs its nets on the app's own ONNX Runtime and the models the app ships; ONNX
Runtime is in neither the library nor its release zip. The release's `headshot-android-<version>.zip`
also carries the three models the library reads in `models/headshot`, with their `LICENSE`.

The demo page (`packages/headshot/demo`, and the GitHub Pages site made from it) also contains:

| Component | Version | Licence | Where it is |
|-----------|---------|---------|-------------|
| three.js | 0.187.0 | MIT, copyright three.js authors | `demo/vendor/three`, copied there by the build with its `LICENSE` beside it |
| Textures, models and skies from Poly Haven (https://polyhaven.com) | | CC0 1.0 | `demo/assets`, made smaller, each texture and model under its Poly Haven name. `trees.webp` is a picture made from Poly Haven's fir models, and the skies are `kloofendal_48d_partly_cloudy_puresky` (shooter) and `table_mountain_2_puresky` (driving) |

## What is ported from another project's source

Parts of the tracker in `crates/headshot` are ports of, or closely reproduce, code from
opentrack (https://github.com/opentrack/opentrack):

- `smoothing.rs`: the Accela filter, a port of opentrack's `filter-accela` by Stanislaw
  Halik.
- `tracker.rs`, `preprocess.rs` and `quat.rs`: model-input preprocessing, ROI tracking
  behaviour, `transform_to_world_pose` and `rotation_from_two_vectors`, derived from
  opentrack's `tracker-neuralnet` by Michael "DaWelter" Welter, including the 129x129
  grayscale crop and the percentile brightness normalisation from `model_adapters.cpp`.

No opentrack model weights are in this repository or in anything built from it.
opentrack's `filter-accela` and `tracker-neuralnet` sources carry these notices, under the
ISC licence:

    Copyright (c) 2012-2016 Stanislaw Halik
    Copyright (c) 2021 Michael Welter <michael@welter-4d.de>

    Permission to use, copy, modify, and/or distribute this software for any
    purpose with or without fee is hereby granted, provided that the above
    copyright notice and this permission notice appear in all copies.

opentrack's `OPENTRACK-LICENSING.txt` gives the warranty terms for its modules:

    Unless warranty terms are specified in particular licensing terms, the
    following warranty disclaimer terms apply:

    THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
    IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
    FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
    AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
    LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
    OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
    SOFTWARE.

`crates/headshot/src/camera_tilt.rs` reproduces parts of GeoCalib's code
(https://github.com/cvg/GeoCalib at commit 1dedb29, copyright 2024 ETH Zurich, under the
Apache License 2.0, whose text is at the end of this file): the frame's resizing and crop for
the network, and the Levenberg-Marquardt fit of roll, pitch and focal length to the network's
fields, with its residuals, Huber loss, damping and starting focal length. Its own changes: it
reads one grey frame, starts roll and pitch from the fields, and steps roll and pitch as
numbers in place of on the sphere. It is compiled into everything built from the `headshot`
crate.

## What is taken from another project's data

`MODEL` in `crates/headshot-ffi/src/pnp.rs`, the 61 points of an average face that the Vision
tracker fits Apple Vision's landmarks to, was taken from ICT-FaceKit's generic neutral mesh
(https://github.com/ICT-VGL/ICT-FaceKit, the ICT Face Model Light), copyright USC Institute for
Creative Technologies, under the MIT licence: each point is where Vision puts that landmark on
the mesh drawn facing the camera, then made symmetric. It is compiled into `libheadshot_ffi.a`
and `headshot-vision`. The MIT notice it is under is at the end of this file.

## Methods credited

The One Euro filter in `crates/headshot/src/smoothing.rs` follows the method of Géry Casiez,
Nicolas Roussel and Daniel Vogel, "1€ Filter: A Simple Speed-based Low-pass Filter for Noisy
Input in Interactive Systems" (CHI 2012).

`crates/headshot/tests/data/accela-cases.json` is copied from cameraunlock-core
(itsloopyo's own, MIT) at `0d2ee207fb84a831cddb5085c3e4b0fe2aa14538`, with its description
reworded.

---

## Headshot models

The files in `models/headshot` are Headshot, itsloopyo's own models, copyright itsloopyo, under
the Headshot Model Licence in `models/headshot/LICENSE`: free to use, with a credit and this repository's
address, in any game, in tools made specifically for game developers and in software that is
not commercial, but not in other commercial software, not in a head, face or eye tracking
product or service offered to others, and not to train, tune or distil another model that
tracks heads, faces or eyes.
They are not under the MIT licence the code is under.

- `head-localizer.onnx` (SHA-256 prefix `97ffe9dd`) is the localizer, which finds the head in
  the frame, and `head-landmarks.onnx` (`fbebbd91`) the landmark net, which checks a crop holds
  a face.
- `pose-c5.onnx` (`d4f5b7ae`) is the pose net the runtime runs, and `pose-c5-int8conv.onnx`
  (`48254eee`) is its export with int8 convolutions.
- The npm package's `pose-c5-batch.onnx` is the float pose net with a dynamic batch size,
  written by `tools/batch_models.py`, and its `pose-c5-u7.bin` is the weights of
  `pose-c5-int8conv.onnx` in the form `crates/headshot-posenet` reads, written by
  `tools/pose_weights.py`. Both are the models above, under the same licence.

The models keep the input size and tensor names of opentrack's `tracker-neuralnet` models
(a 129x129 crop, `logit_box`, `pos_size`), so that the pipeline ported from it can run
them; no opentrack model weights are among them.

### How the models were made

itsloopyo trained all of them. pose-c5 started from random weights and was fine-tuned from
that start in several steps; its weights are the average of the last three epochs of the last
one. The localizer's and the landmark net's training code loads no pretrained backbone. None of
them holds pretrained image weights (ImageNet or the like), and other people's work went into
the training as follows.

- **Renders**: synthetic heads built on the ICT Face Model Light (copyright USC Institute for
  Creative Technologies, MIT), lit by and set against Poly Haven HDRIs (CC0). The landmark
  net's labels are the ICT mesh's own points; the localizer also took head-free views from the
  same HDRIs as negatives. Every net trained on renders.
- **Renders passed through Stable Diffusion XL** (image to image, for realism): RealVisXL V4.0
  and the SDXL ControlNets and VAE used with it, under the CreativeML Open RAIL++-M, Apache-2.0
  and MIT licences. pose-c5 trained on these pictures. It holds no part of those models.
- **Pictures of invented people made with Stable Diffusion XL** (from text alone, with
  RealVisXL V4.0 again), for pose-c5. It holds no part of that model.
- **Video of people from DVIDS**, the U.S. Department of War's media service
  (https://www.dvidshub.net), from videos whose pages mark them public domain, for pose-c5.
  The appearance of U.S. Department of War (DoW) visual information does not imply or
  constitute DoW endorsement.
- **Microsoft's VCD2 webcam clips** (Community Data License Agreement - Permissive 2.0), for
  pose-c5.
- **Video of people from Wikimedia Commons**, for pose-c5: clips that are CC0 or public domain,
  and the CC BY clips credited below. Frames were cropped and turned grey.
- **Labels for the video frames and the invented people**: rotation is the average of four
  pose nets itsloopyo trained on Meta's DINOv2 ViT-L/14 with registers (Apache-2.0). They
  learned from the renders and the owner's recordings. After pose-c5's first step on video, one
  of the four was trained further on the group's own labels for DVIDS and VCD2 frames.
  Position came from an itsloopyo net trained from random weights on the renders and the
  owner's recordings. None of these nets is in the models.
- **Google's MediaPipe** (Apache-2.0): its BlazeFace detector found and cropped the faces in the
  video frames and the invented people. The face model its Face Landmarker fits gave the head
  size for most of the video frames, with the scale set on the owner's recordings, and the
  factors the renders' head sizes are scaled by. No MediaPipe output is a
  rotation label pose-c5 learned from.
- **The owner's own recordings**, labelled with fiducial markers and with Apple's ARKit face
  tracking, for pose-c5 and the localizer; the int8 pose net was calibrated on frames from
  them. One more of the owner's recordings was labelled as the video frames are.

The Wikimedia Commons clips under CC BY:

| Clip | By | Licence |
|------|----|---------|
| [Whose Knowledge counts Recorded talk1](https://commons.wikimedia.org/wiki/File:Whose_Knowledge_counts_Recorded_talk1.webm) | Natty99gh | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) |
| [Albert 20180728 Nds](https://commons.wikimedia.org/wiki/File:Albert_20180728_Nds.webm) | Wikitongues | CC BY 4.0 |
| [Anna Speaking Kildin Sámi and Russian](https://commons.wikimedia.org/wiki/File:Anna_Speaking_Kildin_S%C3%A1mi_and_Russian.webm) | Wikitongues, Inc | CC BY 4.0 |
| [Naif speaking Maranao](https://commons.wikimedia.org/wiki/File:Naif_speaking_Maranao.webm) | Wikitongues, Inc | CC BY 4.0 |
| [Pádraig Phádraig Thomáis speaking Irish Gaelic (Mayo dialect)](https://commons.wikimedia.org/wiki/File:P%C3%A1draig_Ph%C3%A1draig_Thom%C3%A1is_speaking_Irish_Gaelic_%28Mayo_dialect%29.webm) | Wikitongues, Inc | CC BY 4.0 |
| [Pema speaking Kurtöp](https://commons.wikimedia.org/wiki/File:Pema_speaking_Kurt%C3%B6p.webm) | Wikitongues, Inc | CC BY 4.0 |
| [Umar speaking Central Kanuri](https://commons.wikimedia.org/wiki/File:Umar_speaking_Central_Kanuri.webm) | Wikitongues, Inc | CC BY 4.0 |
| [Davos 2015 - An Insight, an Idea with Mario Molina](https://commons.wikimedia.org/wiki/File:Davos_-_2015_-_An_Insight_an_Idea_with_Mario_Molina.webm) | World Economic Forum | [CC BY 3.0](https://creativecommons.org/licenses/by/3.0/) |
| [I Became Famous in China - Facts about China - Shamian Island - China Vlogs](https://commons.wikimedia.org/wiki/File:I_Became_Famous_in_China_-_Facts_about_China_-_Shamian_Island_-_China_Vlogs.webm) | Ontari Prayanikudu | CC BY 3.0 |

The ICT Face Model Light's notice, which covers the renders above and the points in
`crates/headshot-ffi/src/pnp.rs`:

Copyright (c) 2020 USC Institute for Creative Technologies

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.

GeoCalib's licence, which covers the parts of `crates/headshot/src/camera_tilt.rs` above:

                                 Apache License
                           Version 2.0, January 2004
                        http://www.apache.org/licenses/

   TERMS AND CONDITIONS FOR USE, REPRODUCTION, AND DISTRIBUTION

   1. Definitions.

      "License" shall mean the terms and conditions for use, reproduction,
      and distribution as defined by Sections 1 through 9 of this document.

      "Licensor" shall mean the copyright owner or entity authorized by
      the copyright owner that is granting the License.

      "Legal Entity" shall mean the union of the acting entity and all
      other entities that control, are controlled by, or are under common
      control with that entity. For the purposes of this definition,
      "control" means (i) the power, direct or indirect, to cause the
      direction or management of such entity, whether by contract or
      otherwise, or (ii) ownership of fifty percent (50%) or more of the
      outstanding shares, or (iii) beneficial ownership of such entity.

      "You" (or "Your") shall mean an individual or Legal Entity
      exercising permissions granted by this License.

      "Source" form shall mean the preferred form for making modifications,
      including but not limited to software source code, documentation
      source, and configuration files.

      "Object" form shall mean any form resulting from mechanical
      transformation or translation of a Source form, including but
      not limited to compiled object code, generated documentation,
      and conversions to other media types.

      "Work" shall mean the work of authorship, whether in Source or
      Object form, made available under the License, as indicated by a
      copyright notice that is included in or attached to the work
      (an example is provided in the Appendix below).

      "Derivative Works" shall mean any work, whether in Source or Object
      form, that is based on (or derived from) the Work and for which the
      editorial revisions, annotations, elaborations, or other modifications
      represent, as a whole, an original work of authorship. For the purposes
      of this License, Derivative Works shall not include works that remain
      separable from, or merely link (or bind by name) to the interfaces of,
      the Work and Derivative Works thereof.

      "Contribution" shall mean any work of authorship, including
      the original version of the Work and any modifications or additions
      to that Work or Derivative Works thereof, that is intentionally
      submitted to Licensor for inclusion in the Work by the copyright owner
      or by an individual or Legal Entity authorized to submit on behalf of
      the copyright owner. For the purposes of this definition, "submitted"
      means any form of electronic, verbal, or written communication sent
      to the Licensor or its representatives, including but not limited to
      communication on electronic mailing lists, source code control systems,
      and issue tracking systems that are managed by, or on behalf of, the
      Licensor for the purpose of discussing and improving the Work, but
      excluding communication that is conspicuously marked or otherwise
      designated in writing by the copyright owner as "Not a Contribution."

      "Contributor" shall mean Licensor and any individual or Legal Entity
      on behalf of whom a Contribution has been received by Licensor and
      subsequently incorporated within the Work.

   2. Grant of Copyright License. Subject to the terms and conditions of
      this License, each Contributor hereby grants to You a perpetual,
      worldwide, non-exclusive, no-charge, royalty-free, irrevocable
      copyright license to reproduce, prepare Derivative Works of,
      publicly display, publicly perform, sublicense, and distribute the
      Work and such Derivative Works in Source or Object form.

   3. Grant of Patent License. Subject to the terms and conditions of
      this License, each Contributor hereby grants to You a perpetual,
      worldwide, non-exclusive, no-charge, royalty-free, irrevocable
      (except as stated in this section) patent license to make, have made,
      use, offer to sell, sell, import, and otherwise transfer the Work,
      where such license applies only to those patent claims licensable
      by such Contributor that are necessarily infringed by their
      Contribution(s) alone or by combination of their Contribution(s)
      with the Work to which such Contribution(s) was submitted. If You
      institute patent litigation against any entity (including a
      cross-claim or counterclaim in a lawsuit) alleging that the Work
      or a Contribution incorporated within the Work constitutes direct
      or contributory patent infringement, then any patent licenses
      granted to You under this License for that Work shall terminate
      as of the date such litigation is filed.

   4. Redistribution. You may reproduce and distribute copies of the
      Work or Derivative Works thereof in any medium, with or without
      modifications, and in Source or Object form, provided that You
      meet the following conditions:

      (a) You must give any other recipients of the Work or
          Derivative Works a copy of this License; and

      (b) You must cause any modified files to carry prominent notices
          stating that You changed the files; and

      (c) You must retain, in the Source form of any Derivative Works
          that You distribute, all copyright, patent, trademark, and
          attribution notices from the Source form of the Work,
          excluding those notices that do not pertain to any part of
          the Derivative Works; and

      (d) If the Work includes a "NOTICE" text file as part of its
          distribution, then any Derivative Works that You distribute must
          include a readable copy of the attribution notices contained
          within such NOTICE file, excluding those notices that do not
          pertain to any part of the Derivative Works, in at least one
          of the following places: within a NOTICE text file distributed
          as part of the Derivative Works; within the Source form or
          documentation, if provided along with the Derivative Works; or,
          within a display generated by the Derivative Works, if and
          wherever such third-party notices normally appear. The contents
          of the NOTICE file are for informational purposes only and
          do not modify the License. You may add Your own attribution
          notices within Derivative Works that You distribute, alongside
          or as an addendum to the NOTICE text from the Work, provided
          that such additional attribution notices cannot be construed
          as modifying the License.

      You may add Your own copyright statement to Your modifications and
      may provide additional or different license terms and conditions
      for use, reproduction, or distribution of Your modifications, or
      for any such Derivative Works as a whole, provided Your use,
      reproduction, and distribution of the Work otherwise complies with
      the conditions stated in this License.

   5. Submission of Contributions. Unless You explicitly state otherwise,
      any Contribution intentionally submitted for inclusion in the Work
      by You to the Licensor shall be under the terms and conditions of
      this License, without any additional terms or conditions.
      Notwithstanding the above, nothing herein shall supersede or modify
      the terms of any separate license agreement you may have executed
      with Licensor regarding such Contributions.

   6. Trademarks. This License does not grant permission to use the trade
      names, trademarks, service marks, or product names of the Licensor,
      except as required for reasonable and customary use in describing the
      origin of the Work and reproducing the content of the NOTICE file.

   7. Disclaimer of Warranty. Unless required by applicable law or
      agreed to in writing, Licensor provides the Work (and each
      Contributor provides its Contributions) on an "AS IS" BASIS,
      WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or
      implied, including, without limitation, any warranties or conditions
      of TITLE, NON-INFRINGEMENT, MERCHANTABILITY, or FITNESS FOR A
      PARTICULAR PURPOSE. You are solely responsible for determining the
      appropriateness of using or redistributing the Work and assume any
      risks associated with Your exercise of permissions under this License.

   8. Limitation of Liability. In no event and under no legal theory,
      whether in tort (including negligence), contract, or otherwise,
      unless required by applicable law (such as deliberate and grossly
      negligent acts) or agreed to in writing, shall any Contributor be
      liable to You for damages, including any direct, indirect, special,
      incidental, or consequential damages of any character arising as a
      result of this License or out of the use or inability to use the
      Work (including but not limited to damages for loss of goodwill,
      work stoppage, computer failure or malfunction, or any and all
      other commercial damages or losses), even if such Contributor
      has been advised of the possibility of such damages.

   9. Accepting Warranty or Additional Liability. While redistributing
      the Work or Derivative Works thereof, You may choose to offer,
      and charge a fee for, acceptance of support, warranty, indemnity,
      or other liability obligations and/or rights consistent with this
      License. However, in accepting such obligations, You may act only
      on Your own behalf and on Your sole responsibility, not on behalf
      of any other Contributor, and only if You agree to indemnify,
      defend, and hold each Contributor harmless for any liability
      incurred by, or claims asserted against, such Contributor by reason
      of your accepting any such warranty or additional liability.

   END OF TERMS AND CONDITIONS

   Copyright 2024 ETH Zurich

   Licensed under the Apache License, Version 2.0 (the "License");
   you may not use this file except in compliance with the License.
   You may obtain a copy of the License at

       http://www.apache.org/licenses/LICENSE-2.0

   Unless required by applicable law or agreed to in writing, software
   distributed under the License is distributed on an "AS IS" BASIS,
   WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
   See the License for the specific language governing permissions and
   limitations under the License.
