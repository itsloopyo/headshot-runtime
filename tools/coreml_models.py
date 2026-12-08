# SPDX-License-Identifier: MIT
# Copyright (c) 2026 itsloopyo
"""Writes the native tracker's Core ML nets for macOS: the float pose net (pose-c5), the localizer
and the landmark net as Core ML ML Programs in half precision, which Apple's Neural Engine runs.
The pose net is written with a fixed batch of 4 (a tracked frame's reads by default,
PoseReads::Four's narrow crop and centre, left and right windows; a frame of another set, which the
native tracker reads once it is sent `pose-reads`, runs up to four reads at a time) and of 1 (the
upright depth read); the
localizer and the landmark net, which the lane reads one at a time, with a batch of 1. The
pose batches are crates/headshot-host/src/coreml.rs's BATCHES. The macOS tracker runs them
through Core ML itself (crates/headshot-host/src/coreml.m) and falls back to ONNX Runtime's
CPU where they do not load. The iOS engine library
reads them too, and the tilt programs below, compiled by tools/ios_engine.py. They are written into <out dir>/headshot, with the Headshot Model
Licence (<models dir>/headshot/LICENSE) beside them.

    python -I tools/coreml_models.py <models dir> <out dir>

Why not ONNX Runtime's Core ML provider: it never put the pose net on the Neural Engine. In
float it ran it on Core ML's CPU, no faster than ONNX Runtime's own; in half precision its
Reshape (the group norms' reshapes) is not supported, so the net was cut into 22 pieces. Written
here op by op with coremltools' builder, each net is one Core ML program.

The ops are the ONNX nets', one for one: Conv, the group norms' Reshape / InstanceNormalization
/ Reshape (their Shape is the known shape), Mul, Add, Sub, Div, Clip, GlobalAveragePool,
ReduceMean, ReduceSum, ReduceL2, Flatten, Gemm, and the heads' Gather (one channel of a map),
Softmax, Tanh, Exp, Sigmoid, Squeeze, Unsqueeze and Concat. Any other op stops the tool. Inputs
and outputs are float and named as the ONNX nets' are. Each is checked on this Mac: the float
program's reads against the ONNX net's own (run by ONNX's reference evaluator, on the first few
reads), and the half-precision program's, on Core ML's CPU and on the Neural Engine, against the
float program's within each output's tolerance.

Half precision holds for both heads: the localizer's Exp is of a Clip to [-4, 1.5] (at most
e^1.5), its Softmax and the landmark net's are Core ML's own, which take the maximum off first,
and every sum is of a softmax's weights (at most 1) times a value of order 1.

It also writes the camera tilt net (models/geocalib, GeoCalib's, under CC BY 4.0) for the Vision
tracker (vision/main.swift), into <out dir>/geocalib with that folder's LICENSE: one program for
each input size in TILT_SIZES, in float32, its int8 weights kept as they are. See tilt_program.

    python -I tools/coreml_models.py <models dir> <out dir> [<recording>]

<recording> is a folder `headshot-vision capture` wrote: the tilt programs are then checked on its
first frame as well as on a drawn room.
"""

import faulthandler
import shutil
import sys
import time
from dataclasses import dataclass
from pathlib import Path

import numpy as np
import onnx
from onnx import numpy_helper
from onnx.reference import ReferenceEvaluator
import onnxruntime as ort
import coremltools as ct
from coremltools.converters.mil import Builder as mb
from coremltools.converters.mil.mil import types


# The pose net's batches: a tracked frame's reads by default, and the upright depth read.
POSE_BATCHES = (4, 1)


@dataclass(frozen=True)
class Net:
    source: str
    written: str
    input: str
    # (channels, height, width) of one read.
    shape: tuple
    # Each output's name and the most a half-precision read may differ from the float one by:
    # one for all its values, or one for each place along its last axis.
    outputs: dict
    batches: tuple
    # The range of the tracker's inputs, which the test reads are drawn from.
    low: float
    high: float


NETS = (
    # Sizes and offsets in units of the crop, and a unit quaternion's parts; half precision
    # measured 2e-3 to 7e-3 on tch_a.
    Net("headshot/pose-c5.onnx", "headshot/pose-c5-b{batch}.mlpackage", "input", (1, 129, 129), {"pos_size": 1e-2, "quat": 1e-2}, POSE_BATCHES, -1.0, 1.0),
    # [logit, x0, y0, x1, y1]: the logit, put through a sigmoid against a threshold (half
    # precision measured up to 1.6e-2), and the corners in [-1, 1] of the 288 x 224 canvas (up to
    # 8e-3, about a pixel of it; 1.5e-2 is about two).
    Net("headshot/head-localizer.onnx", "headshot/head-localizer.mlpackage", "x", (1, 224, 288), {"logit_box": (5e-2, 1.5e-2, 1.5e-2, 1.5e-2, 1.5e-2)}, (1,), -0.5, 0.5),
    # The 68 landmarks' places in the crop's [-1, 1], and their visibility, a sigmoid's 0 to 1
    # (the tracker takes only the visibility's mean, against thresholds of a tenth or more; half
    # precision measured up to 1.2e-2 on one landmark, the mean far less).
    Net("headshot/head-landmarks.onnx", "headshot/head-landmarks.mlpackage", "input", (1, 129, 129), {"landmarks": 2e-2, "visibility": 2e-2}, (1,), -1.0, 1.0),
)
# The float program agrees with the ONNX net to rounding.
FLOAT_TOLERANCE = 1e-4
# Reads of the batch checked against the ONNX net (its reference evaluator is slow).
REFERENCE_READS = 2
# Half precision's smallest normal number: a Clip's floor under it (the quaternion's norm is
# floored at 1e-8 before it divides) would be 0 in half precision, and its divide by it inf.
HALF_TINY = 6.1e-5


def written_name(net: Net, batch: int) -> str:
    return net.written.format(batch=batch)


def attr(n: onnx.NodeProto, name: str, default=None):
    for a in n.attribute:
        if a.name == name:
            return onnx.helper.get_attribute_value(a)
    return default


def axes_of(n: onnx.NodeProto, i: list) -> list | None:
    """An op's axes, an attribute before opset 13 (and still ReduceMean's in 17), an input after."""
    a = attr(n, "axes")
    if a is not None:
        return [int(x) for x in a]
    if len(i) > 1 and i[1] is not None:
        return [int(x) for x in np.atleast_1d(i[1])]
    return None


def program(m: onnx.ModelProto, net: Net, batch: int):
    g = m.graph
    (inp,) = g.input
    assert inp.name == net.input, inp.name
    assert [o.name for o in g.output] == list(net.outputs), [o.name for o in g.output]
    init = {i.name: numpy_helper.to_array(i) for i in g.initializer}
    # (Softmax is over one axis from opset 13; before, over every axis from it on, flattened.)
    opset = max(o.version for o in m.opset_import if o.domain in ("", "ai.onnx"))
    assert opset >= 13, f"{net.source}: opset {opset}, before the ops this tool writes"

    def body(x):
        v = dict(init)
        v[net.input] = x
        for n in g.node:
            i = [v[x] if x else None for x in n.input]
            o, t = n.output[0], n.op_type
            if t == "Constant":
                v[o] = numpy_helper.to_array(n.attribute[0].t)
            elif t == "Shape":
                v[o] = np.array(i[0].shape, np.int64)
            elif t == "Reshape":
                assert not attr(n, "allowzero", 0), f"{n.name}: allowzero"
                shape = [int(s) for s in i[1]]
                v[o] = mb.reshape(x=i[0], shape=[i[0].shape[k] if s == 0 else s for k, s in enumerate(shape)])
            elif t == "Conv":
                p = attr(n, "pads", [0, 0, 0, 0])
                assert attr(n, "auto_pad", b"NOTSET") in (b"NOTSET", "NOTSET"), f"{n.name}: auto_pad"
                v[o] = mb.conv(
                    x=i[0], weight=i[1], bias=i[2] if len(i) > 2 else None, strides=attr(n, "strides", [1, 1]),
                    # (ONNX's pads are the starts then the ends; Core ML's each axis's start and end.)
                    pad_type="custom", pad=[p[0], p[2], p[1], p[3]], dilations=attr(n, "dilations", [1, 1]), groups=attr(n, "group", 1),
                )
            elif t == "InstanceNormalization":
                v[o] = mb.instance_norm(x=i[0], gamma=i[1].astype(np.float32), beta=i[2].astype(np.float32), epsilon=attr(n, "epsilon", 1e-5))
            elif t == "Mul":
                v[o] = mb.mul(x=i[0], y=i[1])
            elif t == "Add":
                v[o] = mb.add(x=i[0], y=i[1])
            elif t == "Sub":
                v[o] = mb.sub(x=i[0], y=i[1])
            elif t == "Div":
                v[o] = mb.real_div(x=i[0], y=i[1])
            elif t == "Clip":
                lo = float(i[1]) if len(i) > 1 and i[1] is not None else -65504.0
                if 0.0 < lo < HALF_TINY:
                    lo = HALF_TINY
                hi = float(i[2]) if len(i) > 2 and i[2] is not None else 65504.0
                v[o] = mb.clip(x=i[0], alpha=lo, beta=hi)
            elif t == "Tanh":
                v[o] = mb.tanh(x=i[0])
            elif t == "Sigmoid":
                v[o] = mb.sigmoid(x=i[0])
            elif t == "Exp":
                # (Half precision's largest number is e^11.09: what the nets take the Exp of is clipped well under it.)
                v[o] = mb.exp(x=i[0])
            elif t == "Softmax":
                # (Opset 13's: over the one axis.)
                v[o] = mb.softmax(x=i[0], axis=attr(n, "axis", -1))
            elif t == "GlobalAveragePool":
                v[o] = mb.reduce_mean(x=i[0], axes=[2, 3], keep_dims=True)
            elif t in ("ReduceMean", "ReduceSum", "ReduceL2"):
                axes = axes_of(n, i)
                assert axes is not None and not attr(n, "noop_with_empty_axes", 0), f"{n.name}: a reduce with no axes"
                reduce = {"ReduceMean": mb.reduce_mean, "ReduceSum": mb.reduce_sum, "ReduceL2": mb.reduce_l2_norm}[t]
                v[o] = reduce(x=i[0], axes=axes, keep_dims=bool(attr(n, "keepdims", 1)))
            elif t == "Gather":
                # One channel of a map, by a constant index: as ONNX's with a scalar index, the axis goes.
                index = np.asarray(i[1])
                assert index.ndim == 0, f"{n.name}: a Gather of more than one index"
                rank = len(i[0].shape)
                axis = attr(n, "axis", 0) % rank
                index = int(index) % i[0].shape[axis]
                v[o] = mb.squeeze(x=mb.slice_by_size(x=i[0], begin=[index if k == axis else 0 for k in range(len(i[0].shape))], size=[1 if k == axis else -1 for k in range(len(i[0].shape))]), axes=[axis])
            elif t == "Squeeze":
                v[o] = mb.squeeze(x=i[0], axes=axes_of(n, i))
            elif t == "Unsqueeze":
                v[o] = mb.expand_dims(x=i[0], axes=axes_of(n, i))
            elif t == "Concat":
                v[o] = mb.concat(values=i, axis=attr(n, "axis"))
            elif t == "Flatten":
                assert attr(n, "axis", 1) == 1, f"{n.name}: axis"
                v[o] = mb.reshape(x=i[0], shape=[batch, -1])
            elif t == "Gemm":
                assert attr(n, "alpha", 1.0) == 1.0 and attr(n, "beta", 1.0) == 1.0 and not attr(n, "transA", 0), f"{n.name}: a Gemm that is not x W^T + b"
                w = i[1] if attr(n, "transB", 0) else i[1].T
                v[o] = mb.linear(x=i[0], weight=w, bias=i[2])
            else:
                raise SystemExit(f"{net.source}, {n.name}: {t}, an op this tool does not write")
        return tuple(mb.identity(x=v[o.name], name=o.name) for o in g.output)

    # (The builder names a program's input after its function's argument.)
    named = {}
    exec(f"def main({net.input}):\n    return body({net.input})", {"body": body}, named)
    return mb.program(input_specs=[mb.TensorSpec(shape=(batch, *net.shape), dtype=types.fp32)], opset_version=ct.target.macOS13)(named["main"])


def inputs(net: Net, batch: int) -> np.ndarray:
    """Noise, then a blank read, then smooth shapes (a bright oval on a gradient) over the rest:
    the softmax heads see a peak as well as noise."""
    rng = np.random.default_rng(0)
    x = rng.uniform(net.low, net.high, (batch, *net.shape)).astype(np.float32)
    _, h, w = net.shape
    yy, xx = np.mgrid[0:h, 0:w].astype(np.float32)
    for k in range(1, batch):
        if k == 1:
            x[k] = 0.0
            continue
        cx, cy, r = rng.uniform(0.3, 0.7) * w, rng.uniform(0.3, 0.7) * h, rng.uniform(0.15, 0.35) * min(h, w)
        oval = np.exp(-(((xx - cx) / r) ** 2 + ((yy - cy) / (1.3 * r)) ** 2))
        picture = 0.3 * xx / w + 0.7 * oval + 0.05 * rng.standard_normal((h, w))
        x[k, 0] = net.low + (net.high - net.low) * np.clip(picture, 0.0, 1.0)
    return x


def checked_reads(net: Net, batch: int) -> int:
    """The reads a net of batch 1 is checked on: noise, blank and two smooth shapes."""
    return 4 if batch == 1 else 1


def write(src: Path, out: Path, net: Net, batch: int) -> None:
    m = onnx.load(src / net.source)
    target = dict(convert_to="mlprogram", minimum_deployment_target=ct.target.macOS13)
    half = ct.convert(program(m, net, batch), compute_precision=ct.precision.FLOAT16, **target)
    full = ct.convert(program(m, net, batch), compute_precision=ct.precision.FLOAT32, compute_units=ct.ComputeUnit.CPU_ONLY, **target)
    reference = ReferenceEvaluator(m)
    halves = [ct.models.MLModel(half.get_spec(), weights_dir=half.weights_dir, compute_units=u) for u in (ct.ComputeUnit.CPU_ONLY, ct.ComputeUnit.CPU_AND_NE)]
    # A batch-1 net is read on several inputs, one run each; a batch's on one run of them all.
    runs = [inputs(net, batch)] if batch > 1 else [x[None] for x in inputs(net, checked_reads(net, batch))]
    worst = {name: np.zeros(np.shape(t)) for name, t in net.outputs.items()}
    checked = 0
    for x in runs:
        want = full.predict({net.input: x})
        for k in range(min(batch, REFERENCE_READS) if batch > 1 else 1):
            ref = dict(zip(net.outputs, reference.run(None, {net.input: x[k : k + 1]})))
            for name in net.outputs:
                off = float(np.abs(ref[name][0] - want[name][k]).max())
                assert off < FLOAT_TOLERANCE, f"{net.source}, batch {batch}, read {checked + k}: the float program's {name} differs from the ONNX net's by {off}"
        for model in halves:
            got = model.predict({net.input: x})
            for name in net.outputs:
                assert got[name].shape == want[name].shape, (name, got[name].shape, want[name].shape)
                off = np.abs(got[name].astype(np.float32) - want[name])
                off = off.max() if worst[name].ndim == 0 else off.reshape(-1, off.shape[-1]).max(0)
                worst[name] = np.maximum(worst[name], off)
        checked += x.shape[0]
    for name, tolerance in net.outputs.items():
        assert np.all(worst[name] < tolerance), f"{net.source}, batch {batch}: a half-precision {name} differs from the float read by {worst[name]}, over {tolerance}"
    path = out / written_name(net, batch)
    if path.exists():
        shutil.rmtree(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    half.save(str(path))
    within = ", ".join(f"{name} within {' '.join(f'{w:.2g}' for w in np.ravel(worst[name]))}" for name in net.outputs)
    print(f"{path}: from {net.source}, batch {batch}, half precision; over {checked} reads, {within} of the float program's")


# The camera tilt net, crates/headshot/src/camera_tilt.rs's TILT_MODEL, and the input sizes it is
# written for (width, height): camera_tilt::input_size of a 16:9 frame and of a 4:3 one. The
# ONNX net takes any multiple of 32; a Core ML program here takes one size, as each Shape in the
# net is worked out for it.
TILT_SOURCE = "geocalib/geocalib-pinhole-int8w.onnx"
TILT_SIZES = ((544, 320), (416, 320))
TILT_WRITTEN = "geocalib/geocalib-pinhole-{width}x{height}.mlpackage"
TILT_OUTPUTS = ("up_field", "up_confidence", "latitude_field", "latitude_confidence")
# How far the program's fields may be from ONNX Runtime's on the same input, both in float32 (up
# is a unit vector, latitude in radians, the confidences from 0 to 1).
TILT_TOLERANCE = 2e-3
# The compute units the Vision tracker loads the tilt programs on (vision/main.swift), and the CPU's.
TILT_UNITS = (ct.ComputeUnit.CPU_AND_GPU, ct.ComputeUnit.CPU_ONLY)


@dataclass(frozen=True)
class Quantized:
    """A DequantizeLinear of an int8 weight, kept as int8 where a Conv takes it."""

    data: np.ndarray
    scale: np.ndarray
    zero_point: np.ndarray
    axis: int

    def floats(self) -> np.ndarray:
        shape = [-1 if k == self.axis else 1 for k in range(self.data.ndim)]
        return ((self.data.astype(np.float32) - self.zero_point.astype(np.float32).reshape(shape)) * self.scale.reshape(shape)).astype(np.float32)


@dataclass(frozen=True)
class Update:
    """One multiplicative update of a matrix decomposition, `prev * (src @ other) / (prev @ (otherᵀ @
    other) + eps)`, as the net has it unrolled: the names of its inputs and the nodes it is made of."""

    prev: str
    other: str
    src: str
    eps: float
    nodes: tuple


@dataclass(frozen=True)
class NmfLoop:
    """The full steps of one of the net's two matrix decompositions (the decoders' "hamburger"
    blocks), each a coef update and then a bases update, written as one while_loop. The ONNX net
    has them unrolled, seven steps each, and Core ML's load time grows about twelvefold with each
    unrolled step past six: on GitHub's macOS runner six loaded in 0.2 s, seven in 1.9 s and eight
    in 25 s, and the whole net never finished loading. The loop loads in 0.1 s."""

    x: str
    xt: str
    coef: str
    bases: str
    steps: int
    eps: float
    coef_out: str
    bases_out: str
    # (Nodes by their first output: names are not unique in the net, hundreds are empty.)
    skipped: frozenset
    first: str


def nmf_update(div: onnx.NodeProto, made: dict, consts: dict) -> Update | None:
    """The update ending at `div`, or None if `div` is not one."""

    def made_by(name: str, op: str):
        n = made.get(name)
        return n if n is not None and n.op_type == op else None

    if div.op_type != "Div":
        return None
    mul, add = made_by(div.input[0], "Mul"), made_by(div.input[1], "Add")
    if mul is None or add is None or add.input[1] not in consts:
        return None
    num, den = made_by(mul.input[1], "MatMul"), made_by(add.input[0], "MatMul")
    if num is None or den is None or den.input[0] != mul.input[0]:
        return None
    src, other = num.input
    gram = made_by(den.input[1], "MatMul")
    if gram is None or gram.input[1] != other:
        return None
    turned = made_by(gram.input[0], "Transpose")
    if turned is None or turned.input[0] != other or list(attr(turned, "perm", [])) != [0, 2, 1]:
        return None
    eps = np.asarray(consts[add.input[1]])
    assert eps.size == 1, f"{add.name}: an eps of shape {eps.shape}"
    return Update(mul.input[0], other, src, float(eps.reshape(-1)[0]), (mul, add, num, den, gram, turned, div))


def nmf_loops(m: onnx.ModelProto) -> list[NmfLoop]:
    """Each matrix decomposition in the net whose full steps go into a while_loop. Its last coef
    update, the one after the last full step, is left as the net has it."""
    g = m.graph
    made = {o: n for n in g.node for o in n.output}
    consts = {n.output[0]: numpy_helper.to_array(attr(n, "value")) for n in g.node if n.op_type == "Constant" and attr(n, "value") is not None}
    updates = {n.output[0]: u for n in g.node if (u := nmf_update(n, made, consts)) is not None}
    fed = {name for u in updates.values() for name in (u.prev, u.other)}
    order = {n.output[0]: k for k, n in enumerate(g.node)}
    loops = []
    for out, last in updates.items():
        if out in fed:
            continue
        steps, c, b = [], last.prev, last.other
        while c in updates or b in updates:
            cu, bu = updates.get(c), updates.get(b)
            if cu is None or bu is None or bu.other != c or cu.other != bu.prev or cu.src != last.src or (steps and bu.src != steps[0][1].src):
                raise SystemExit(f"{TILT_SOURCE}: the matrix decomposition before {made[out].name} is not a run of (coef, bases) steps")
            steps.append((cu, bu))
            c, b = cu.prev, bu.prev
        if not steps:
            continue
        eps = {u.eps for step in steps for u in step}
        if len(eps) != 1:
            raise SystemExit(f"{TILT_SOURCE}: the steps before {made[out].name} add different eps: {sorted(eps)}")
        inside = {n.output[0]: n for step in steps for u in step for n in u.nodes}
        # (A node of the steps whose output something outside them reads is kept: the first coef
        # update's numerator is also what the softmax that starts the coef is taken of. A kept node
        # that reads one worked out in the steps would need them unrolled, and stops the tool.)
        read_outside = {x for n in g.node if n.output[0] not in inside for x in n.input}
        kept = {o for o, n in inside.items() if o not in (last.prev, last.other) and any(x in read_outside for x in n.output)}
        skipped = set(inside) - kept
        for o in kept:
            if any(x in skipped for x in inside[o].input):
                raise SystemExit(f"{TILT_SOURCE}: {inside[o].name} is read outside the decomposition's steps and is worked out from them")
        loops.append(NmfLoop(
            x=steps[0][1].src, xt=last.src, coef=c, bases=b, steps=len(steps), eps=eps.pop(),
            coef_out=last.prev, bases_out=last.other, skipped=frozenset(skipped), first=min(skipped, key=order.__getitem__),
        ))
    return loops


def tilt_values(m: onnx.ModelProto, image, dynamic, bases: dict, loops: list, looped) -> dict:
    """Walks the net on `image` (a program's input). Every value that does not depend on the image
    (the weights, the shapes and what is worked out from them) is worked out here by ONNX's
    reference evaluator; each op on the image goes to `dynamic(node, inputs)`, which gives its
    output. Each RandomUniformLike, the random start of one of the net's two matrix
    decompositions, which ONNX Runtime draws afresh at every run, is drawn once here with a fixed
    seed into `bases`, by its output's name: the program keeps them, and the check gives ONNX
    Runtime the same ones. The nodes of each of `loops` are left out, and at the first of them
    `looped(loop, values)` gives the decomposition's coef and bases after its steps. Returns the
    values by name."""
    g = m.graph
    (given,) = g.input
    v = {i.name: numpy_helper.to_array(i) for i in g.initializer}
    v[given.name] = image
    rng = np.random.default_rng(0)
    skipped = {out: loop for loop in loops for out in loop.skipped}
    for n in g.node:
        if n.output[0] in skipped:
            loop = skipped[n.output[0]]
            if n.output[0] == loop.first:
                missing = [x for x in (loop.x, loop.xt, loop.coef, loop.bases) if x not in v]
                assert not missing, f"{n.name}: a matrix decomposition's loop comes before {missing}, which it reads"
                v[loop.coef_out], v[loop.bases_out] = looped(loop, v)
            continue
        i = [v[x] if x else None for x in n.input]
        if n.op_type == "DequantizeLinear":
            assert all(isinstance(x, np.ndarray) for x in i), f"{n.name}: a DequantizeLinear of a value worked out at run time"
            assert i[0].dtype == np.int8, f"{n.name}: a weight of {i[0].dtype}"
            zero = i[2] if len(i) > 2 else np.zeros(i[1].shape, np.int8)
            v[n.output[0]] = Quantized(i[0], i[1].astype(np.float32), zero, attr(n, "axis", 1) % i[0].ndim)
        elif n.op_type == "Shape":
            v[n.output[0]] = np.array(i[0].shape, np.int64)
        elif all(isinstance(x, (np.ndarray, Quantized)) for x in i if x is not None):
            if n.op_type == "RandomUniformLike":
                assert attr(n, "low", 0.0) == 0.0 and attr(n, "high", 1.0) == 1.0 and attr(n, "dtype", onnx.TensorProto.FLOAT) == onnx.TensorProto.FLOAT, n.name
                bases[n.output[0]] = rng.uniform(0.0, 1.0, i[0].shape).astype(np.float32)
                v[n.output[0]] = bases[n.output[0]]
                continue
            feeds = {x: (v[x].floats() if isinstance(v[x], Quantized) else v[x]) for x in n.input if x}
            for name, value in zip(n.output, ReferenceEvaluator(n).run(None, feeds)):
                v[name] = value
        else:
            assert len(n.output) == 1, f"{n.name}: {n.op_type} with {len(n.output)} outputs"
            v[n.output[0]] = dynamic(n, i)
    return v


def tilt_program(m: onnx.ModelProto, width: int, height: int, bases: dict):
    """The tilt net for a `width` by `height` input as a Core ML program, op for op: those on the
    image are Conv, BatchNormalization, LayerNormalization, Add, Mul, Div, MatMul, Transpose,
    Reshape, Squeeze, Gather (the input's channels), Concat, Expand, Erf (GELU), Relu, Sigmoid,
    Tanh, Asin, Softmax, Clip, ReduceL2 and Resize (bilinear, half-pixel); any other stops the
    tool. A Conv's int8 weights stay int8, dequantized as the ONNX net does
    (constexpr_affine_dequantize); its int8 biases, which are small, are stored as float."""

    def floats(x):
        if isinstance(x, Quantized):
            return x.floats()
        if isinstance(x, np.ndarray) and x.dtype == np.float64:
            return x.astype(np.float32)
        return x

    def dynamic(n, i):
        t = n.op_type
        if t == "Conv":
            w = i[1]
            if isinstance(w, Quantized):
                w = mb.constexpr_affine_dequantize(quantized_data=w.data, zero_point=w.zero_point, scale=w.scale, axis=w.axis)
            p = attr(n, "pads", [0, 0, 0, 0])
            assert attr(n, "auto_pad", b"NOTSET") in (b"NOTSET", "NOTSET"), f"{n.name}: auto_pad"
            return mb.conv(
                x=i[0], weight=w, bias=floats(i[2]) if len(i) > 2 else None, strides=attr(n, "strides", [1, 1]),
                pad_type="custom", pad=[p[0], p[2], p[1], p[3]], dilations=attr(n, "dilations", [1, 1]), groups=attr(n, "group", 1),
            )
        if t == "BatchNormalization":
            assert not attr(n, "training_mode", 0), f"{n.name}: training mode"
            return mb.batch_norm(x=i[0], mean=floats(i[3]), variance=floats(i[4]), gamma=floats(i[1]), beta=floats(i[2]), epsilon=attr(n, "epsilon", 1e-5))
        if t == "LayerNormalization":
            rank = len(i[0].shape)
            axis = attr(n, "axis", -1) % rank
            return mb.layer_norm(x=i[0], axes=list(range(axis, rank)), gamma=floats(i[1]), beta=floats(i[2]), epsilon=attr(n, "epsilon", 1e-5))
        if t in ("Add", "Mul", "Div", "Sub", "MatMul"):
            op = {"Add": mb.add, "Mul": mb.mul, "Div": mb.real_div, "Sub": mb.sub, "MatMul": mb.matmul}[t]
            return op(x=floats(i[0]), y=floats(i[1]))
        if t == "Transpose":
            return mb.transpose(x=i[0], perm=attr(n, "perm"))
        if t == "Reshape":
            assert not attr(n, "allowzero", 0), f"{n.name}: allowzero"
            return mb.reshape(x=i[0], shape=[i[0].shape[k] if s == 0 else int(s) for k, s in enumerate(i[1])])
        if t == "Squeeze":
            return mb.squeeze(x=i[0], axes=[int(a) for a in i[1]])
        if t == "Gather":
            assert np.asarray(i[1]).ndim == 1, f"{n.name}: a Gather of other than a list of indices"
            return mb.gather(x=i[0], indices=np.asarray(i[1], np.int32), axis=attr(n, "axis", 0))
        if t == "Concat":
            return mb.concat(values=[floats(x) for x in i], axis=attr(n, "axis"))
        if t == "Expand":
            shape = tuple(np.broadcast_shapes(tuple(i[0].shape), tuple(int(s) for s in i[1])))
            assert len(shape) == len(i[0].shape), f"{n.name}: an Expand that adds axes"
            return mb.tile(x=i[0], reps=[o // s for o, s in zip(shape, i[0].shape)])
        if t in ("Erf", "Relu", "Sigmoid", "Tanh", "Asin"):
            return {"Erf": mb.erf, "Relu": mb.relu, "Sigmoid": mb.sigmoid, "Tanh": mb.tanh, "Asin": mb.asin}[t](x=i[0])
        if t == "Softmax":
            return mb.softmax(x=i[0], axis=attr(n, "axis", -1))
        if t == "Clip":
            assert len(i) > 1 and i[1] is not None, f"{n.name}: a Clip with no floor"
            lo = np.float32(i[1])
            if len(i) < 3 or i[2] is None:
                return mb.maximum(x=i[0], y=lo)
            return mb.clip(x=i[0], alpha=lo, beta=np.float32(i[2]))
        if t == "ReduceL2":
            return mb.reduce_l2_norm(x=i[0], axes=axes_of(n, i), keep_dims=bool(attr(n, "keepdims", 1)))
        if t == "Resize":
            mode, how = attr(n, "mode", b"nearest"), attr(n, "coordinate_transformation_mode", b"half_pixel")
            assert mode in (b"linear", "linear") and how in (b"half_pixel", "half_pixel") and not attr(n, "antialias", 0), f"{n.name}: a Resize other than bilinear and half-pixel"
            h, w = i[0].shape[2:]
            if len(i) > 3 and i[3] is not None:
                size = [int(s) for s in i[3]]
            else:
                assert list(i[2][:2]) == [1.0, 1.0], f"{n.name}: a Resize of the batch or the channels"
                size = [*i[0].shape[:2], int(np.floor(h * i[2][2])), int(np.floor(w * i[2][3]))]
            assert size[:2] == list(i[0].shape[:2]), f"{n.name}: a Resize of the batch or the channels"
            if size[2:] == [h, w]:
                return i[0]
            # (UNALIGN_CORNERS is half-pixel: a sample at (out + 0.5) * in / out - 0.5.)
            return mb.resize_bilinear(x=i[0], target_size_height=size[2], target_size_width=size[3], sampling_mode="UNALIGN_CORNERS")
        if t == "Identity":
            return i[0]
        raise SystemExit(f"{TILT_SOURCE}, {n.name}: {t} on the image, an op this tool does not write")

    def looped(loop: NmfLoop, v: dict):
        x, xt = v[loop.x], v[loop.xt]

        def update(prev, other, src):
            gram = mb.matmul(x=other, y=other, transpose_x=True)
            return mb.real_div(x=mb.mul(x=prev, y=mb.matmul(x=src, y=other)), y=mb.add(x=mb.matmul(x=prev, y=gram), y=np.float32(loop.eps)))

        def body(k, coef, bases):
            coef = update(coef, bases, xt)
            return mb.add(x=k, y=np.int32(1)), coef, update(bases, coef, x)

        _, coef, bases = mb.while_loop(
            _cond=lambda k, coef, bases: mb.less(x=k, y=np.int32(loop.steps)), _body=body,
            loop_vars=(np.int32(0), *(mb.const(val=floats(x)) if isinstance(x, np.ndarray) else x for x in (v[loop.coef], v[loop.bases]))),
        )
        return coef, bases

    loops = nmf_loops(m)
    assert [loop.steps for loop in loops] == [7, 7], f"{TILT_SOURCE}: matrix decompositions of {[loop.steps for loop in loops]} steps, not its two of seven"

    def main(image):
        v = tilt_values(m, image, dynamic, bases, loops, looped)
        return tuple(mb.identity(x=v[name], name=name) for name in TILT_OUTPUTS)

    return mb.program(input_specs=[mb.TensorSpec(shape=(1, 3, height, width), dtype=types.fp32)], opset_version=ct.target.macOS13)(main)


def tilt_check_net(m: onnx.ModelProto, bases: dict) -> bytes:
    """The ONNX net with the random starts a program keeps in place of its RandomUniformLike."""
    c = onnx.ModelProto()
    c.CopyFrom(m)
    for n in c.graph.node:
        if n.output[0] in bases:
            n.CopyFrom(onnx.helper.make_node("Constant", [], [n.output[0]], name=n.name, value=numpy_helper.from_array(bases[n.output[0]])))
    assert sum(n.op_type == "RandomUniformLike" for n in c.graph.node) == 0, "a random start not drawn"
    return c.SerializeToString()


def room(width: int, height: int) -> np.ndarray:
    """A grey picture of a tiled room (floor, ceiling and three walls) from a camera turned off
    level: something with perspective in it for the net to read, for the check."""
    f = width / 2 / np.tan(np.radians(35))
    yy, xx = np.mgrid[0:height, 0:width].astype(np.float64)
    rays = np.stack([(xx - width / 2) / f, (yy - height / 2) / f, np.ones_like(xx)], -1)
    pitch, roll = np.radians(-12), np.radians(4)
    turn_roll = np.array([[np.cos(roll), -np.sin(roll), 0], [np.sin(roll), np.cos(roll), 0], [0, 0, 1]])
    turn_pitch = np.array([[1, 0, 0], [0, np.cos(pitch), np.sin(pitch)], [0, -np.sin(pitch), np.cos(pitch)]])
    # (x right, y down, z ahead.)
    d = rays @ (turn_pitch @ turn_roll).T
    origin = np.array([0.0, -1.5, 0.0])
    hits = []
    for axis, at in ((1, 0.0), (0, -2.0), (0, 2.0), (2, 4.0), (1, -3.0)):
        with np.errstate(divide="ignore", invalid="ignore"):
            t = (at - origin[axis]) / d[..., axis]
        hits.append(np.where(t > 0, t, np.inf))
    t = np.min(hits, 0)
    p = origin + d * t[..., None]
    tiles = (np.floor(p[..., 0] * 2) + np.floor(p[..., 1] * 2) + np.floor(p[..., 2] * 2)) % 2
    shade = 0.35 + 0.4 * tiles + 0.15 * np.argmin(hits, 0) / 4
    return (255 * np.clip(shade / (1 + 0.05 * t), 0, 1)).astype(np.uint8)


def first_frame(recording: Path) -> np.ndarray:
    """The first frame of a recording `headshot-vision capture` wrote."""
    import json

    first = json.loads((recording / "frames.jsonl").read_text(encoding="utf-8").splitlines()[0])
    w, h = first["width"], first["height"]
    return np.frombuffer((recording / "luma.bin").read_bytes()[: w * h], np.uint8).reshape(h, w)


def net_input(grey: np.ndarray, width: int, height: int) -> np.ndarray:
    """A grey picture as the net's input for the check: cut about its centre to the input's
    aspect, sampled to its size, three equal planes in 0..1. (Any picture serves to check the
    program against the ONNX net; the tracker's own input is camera_tilt::input_from_luma's.)"""
    h, w = grey.shape
    if w * height > h * width:
        cw, ch = h * width // height, h
    else:
        cw, ch = w, w * height // width
    x0, y0 = (w - cw) // 2, (h - ch) // 2
    ys = y0 + (np.arange(height) + 0.5) * ch / height
    xs = x0 + (np.arange(width) + 0.5) * cw / width
    plane = grey[ys.astype(int)][:, xs.astype(int)].astype(np.float32) / 255
    return np.repeat(plane[None, None], 3, axis=1)


def write_tilt(src: Path, out: Path, recording: Path | None) -> None:
    m = onnx.load(src / TILT_SOURCE)
    pictures = [("a drawn room", room(1280, 720))]
    if recording is not None:
        pictures.append((f"the first frame of {recording}", first_frame(recording)))
    written = set()
    for width, height in TILT_SIZES:
        bases = {}
        model = ct.convert(
            tilt_program(m, width, height, bases), convert_to="mlprogram", minimum_deployment_target=ct.target.macOS13,
            compute_precision=ct.precision.FLOAT32,
            # (Only its spec and weights are used here: the check below loads it on TILT_UNITS.)
            skip_model_load=True,
        )
        print(f"{TILT_SOURCE} at {width}x{height}: converted; checking it against ONNX Runtime", flush=True)
        assert len(bases) == 2, f"{TILT_SOURCE}: {len(bases)} random starts, not its two decompositions'"
        session = ort.InferenceSession(tilt_check_net(m, bases), providers=["CPUExecutionProvider"])
        loaded = []
        for u in TILT_UNITS:
            loaded.append(ct.models.MLModel(model.get_spec(), weights_dir=model.weights_dir, compute_units=u))
            print(f"{TILT_SOURCE} at {width}x{height}: loaded by Core ML on {u.name}", flush=True)
        worst = dict.fromkeys(TILT_OUTPUTS, 0.0)
        for what, grey in pictures:
            x = net_input(grey, width, height)
            started = time.monotonic()
            want = dict(zip(TILT_OUTPUTS, session.run(list(TILT_OUTPUTS), {"image": x})))
            print(f"{TILT_SOURCE} at {width}x{height}, {what}: ONNX Runtime read it in {time.monotonic() - started:.1f} s", flush=True)
            for u, program in zip(TILT_UNITS, loaded):
                started = time.monotonic()
                got = program.predict({"image": x})
                print(f"{TILT_SOURCE} at {width}x{height}, {what}: Core ML on {u.name} read it in {time.monotonic() - started:.1f} s", flush=True)
                for name in TILT_OUTPUTS:
                    assert got[name].shape == want[name].shape, f"{width}x{height}, {what}, {u}: {name} is {got[name].shape}, not {want[name].shape}"
                    worst[name] = max(worst[name], float(np.abs(got[name] - want[name]).max()))
        for name, off in worst.items():
            assert off < TILT_TOLERANCE, f"{TILT_SOURCE} at {width}x{height}: the program's {name} differs from ONNX Runtime's by {off}, over {TILT_TOLERANCE}"
        path = out / TILT_WRITTEN.format(width=width, height=height)
        if path.exists():
            shutil.rmtree(path)
        path.parent.mkdir(parents=True, exist_ok=True)
        model.save(str(path))
        written.add(path.name)
        within = ", ".join(f"{name} within {off:.2g}" for name, off in worst.items())
        print(f"{path}: from {TILT_SOURCE}, {width}x{height}, float32; on {' and '.join(w for w, _ in pictures)}, {within} of ONNX Runtime's")
    for old in (out / "geocalib").glob("geocalib-pinhole-*.mlpackage"):
        if old.name not in written:
            shutil.rmtree(old)
            print(f"{old}: removed, as no tilt model the Vision tracker loads")
    # GeoCalib's licence, not the Headshot Model Licence, goes with every copy of its weights.
    shutil.copyfile(src / "geocalib" / "LICENSE", out / "geocalib" / "LICENSE")


def main() -> None:
    if len(sys.argv) not in (3, 4):
        sys.exit("python -I tools/coreml_models.py <models dir> <out dir> [<recording>]")
    # (Each pose, localizer and landmark net is written and checked in seconds on GitHub's macOS
    # runner. A Core ML call that never returns stops the tool after half an hour with every
    # thread's stack, rather than leaving a CI job silent for hours.)
    faulthandler.dump_traceback_later(30 * 60, exit=True)
    src, out = Path(sys.argv[1]), Path(sys.argv[2])
    recording = Path(sys.argv[3]) if len(sys.argv) == 4 else None
    out.mkdir(parents=True, exist_ok=True)
    written = set()
    for net in NETS:
        for batch in net.batches:
            write(src, out, net, batch)
            written.add(written_name(net, batch))
    # A pose model of an earlier pose net or batch, which the tracker no longer loads, does not
    # go into the package with these.
    for old in (out / "headshot").glob("pose-*.mlpackage"):
        if old.relative_to(out).as_posix() not in written:
            shutil.rmtree(old)
            print(f"{old}: removed, as no pose model the tracker loads")
    # The model licence goes with every copy of the models, converted ones among them.
    shutil.copyfile(src / "headshot" / "LICENSE", out / "headshot" / "LICENSE")
    write_tilt(src, out, recording)


if __name__ == "__main__":
    main()
