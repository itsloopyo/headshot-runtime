# Models

Each folder here has its own licence, and that licence covers only the files in that folder.

- `headshot/`: the Headshot models (the pose net, the localizer and the landmark net), under the
  Headshot Model Licence in `headshot/LICENSE`. They are not MIT like the code.
- `geocalib/`: the camera tilt net, a changed copy of GeoCalib's weights, under CC BY 4.0 in
  `geocalib/LICENSE`, which credits its authors and says what was changed.

The runtime is given this folder as its models folder. It reads `headshot/` always, and
`geocalib/` when it measures the camera's tilt, which it does by default. Whatever you ship from
a folder, ship that folder's `LICENSE` with it.
