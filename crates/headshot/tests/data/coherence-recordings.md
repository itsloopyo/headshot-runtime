The two rotation fixtures were read from local Microsoft LifeCam Studio recordings
at 1280x720 on 6 November 2026, through `pose-plfull-s1-int8.onnx` with the coherence
rejection bypassed so it could not interrupt the measurements.

Columns are capture time in nanoseconds and the raw pose quaternion in w,x,y,z order.
They contain no images. `head-shake-rotations.csv` covers a seated head shaking no;
`chair-rotations.csv` is a six-second excerpt of an empty chair's headrest logo.
Tests also take every other sample to exercise 15 Hz capture gaps.

`head-shake-7fps-rotations.csv` was read on 7 November 2026 through the same model, by
replaying a recording of the owner shaking their head hard through the tracker's
evaluation harness, keeping every other distinct frame (the first nine rows are 15 Hz,
the rest 7.5 Hz). It adds a sixth column: the picture's change inside the head's box
since the previous frame, as `motion::image_change` measured it.
