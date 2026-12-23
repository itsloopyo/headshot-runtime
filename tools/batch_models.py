# SPDX-License-Identifier: LicenseRef-Headshot-Runtime
# Copyright (c) 2026 itsloopyo

"""Writes the browser's GPU pose net: the float pose net with a dynamic batch, so a frame's
reads go to the GPU as one run. (The CPU's is tools/pose_weights.py's.)

    python batch_models.py <models dir> <out dir>

The float pose net's group norms reshape with the batch copied ([0, 8, -1], then back to the
input's own shape), so only its input and outputs need the batch made symbolic. A net
exported with the reshapes folded back to constant shapes with a batch of 1 (as the int8 net
was) has those take 0, which ONNX's Reshape reads as "copy this dimension". Each written net
is checked against the original on ONNX Runtime over a batch of random inputs: every read
must agree with the batch-of-one read to rounding.
"""

import sys
from pathlib import Path

import numpy as np
import onnx
from onnx import numpy_helper
import onnxruntime

NETS = {"pose-c5.onnx": "pose-c5-batch.onnx"}


def batched(m: onnx.ModelProto) -> onnx.ModelProto:
    for t in list(m.graph.input) + list(m.graph.output):
        d = t.type.tensor_type.shape.dim[0]
        assert d.dim_value == 1, f"{t.name} has batch {d.dim_value or d.dim_param}, not 1"
        d.ClearField("dim_value")
        d.dim_param = "N"
    del m.graph.value_info[:]
    shapes = {n.input[1] for n in m.graph.node if n.op_type == "Reshape"}
    for i in m.graph.initializer:
        if i.name in shapes:
            a = numpy_helper.to_array(i)
            if a.size == 4 and a[0] == 1:
                i.CopyFrom(numpy_helper.from_array(np.concatenate([[0], a[1:]]).astype(a.dtype), i.name))
    for n in m.graph.node:
        if n.op_type == "Constant" and n.output[0] in shapes:
            a = numpy_helper.to_array(n.attribute[0].t)
            if a.size == 4 and a[0] == 1:
                n.attribute[0].t.CopyFrom(numpy_helper.from_array(np.concatenate([[0], a[1:]]).astype(a.dtype)))
    onnx.checker.check_model(m)
    return m


def check(original: onnx.ModelProto, batch: onnx.ModelProto, name: str) -> float:
    rng = np.random.default_rng(0)
    x = rng.uniform(-0.5, 0.5, (5, 1, 129, 129)).astype(np.float32)
    one = onnxruntime.InferenceSession(original.SerializeToString(), providers=["CPUExecutionProvider"])
    many = onnxruntime.InferenceSession(batch.SerializeToString(), providers=["CPUExecutionProvider"])
    got = many.run(None, {"input": x})
    worst = 0.0
    for k in range(len(x)):
        want = one.run(None, {"input": x[k : k + 1]})
        for w, g in zip(want, got):
            worst = max(worst, float(np.abs(w[0] - g[k]).max()))
    # A batched convolution sums in another order, so float reads agree to rounding only.
    assert worst < 1e-5, f"{name}: a read in a batch differs from the read alone by {worst}"
    return worst


def main() -> None:
    src, out = Path(sys.argv[1]), Path(sys.argv[2])
    out.mkdir(parents=True, exist_ok=True)
    for name, written in NETS.items():
        original = onnx.load(src / name)
        batch = batched(onnx.load(src / name))
        worst = check(original, batch, name)
        onnx.save(batch, out / written)
        print(f"{out / written}: from {name}; on a batch of 5 every read is within {worst:.2g} of the read alone")


if __name__ == "__main__":
    main()
