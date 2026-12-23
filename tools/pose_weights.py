# SPDX-License-Identifier: LicenseRef-Headshot-Runtime
# Copyright (c) 2026 itsloopyo

"""Writes the browser's CPU pose net: the int8 pose net's weights for crates/headshot-posenet,
which runs the net itself on WebAssembly's int8 dot product.

    python pose_weights.py <models dir> <out dir>

The weights are the int8 net's (pose-c5-int8conv.onnx): int8 per output channel, the stem
in float. Each convolution's input is read as 7 bits rather than the int8 net's 8 (0 to 127,
on twice its step), as WebAssembly's dot product takes one side as 7 bits; its output is kept
exact rather than cut back to 8 bits. The 7-bit net, run here in numpy, is checked against the
float net on ONNX Runtime over crops of smoothed noise.

The file, little-endian:

    "HSPN", u32 version 1, u32 layers (10), then for each convolution:
        u32 out channels, u32 in channels, u32 stride, f32 input step (0 for the float stem),
        f32 x 8 group norm scale, f32 x 8 group norm bias,
        f32 x out channel scale, f32 x out channel bias (the norm's affine),
        the stem: f32 weights [out][in][3][3];
        the rest: f32 x out weight steps, i8 weights [out][in][3][3]
    then f32 pos weights [3][384], f32 x 3 pos bias, f32 quat weights [4][384], f32 x 4 quat bias.
"""

import struct
import sys
from pathlib import Path

import numpy as np
import onnx
from onnx import numpy_helper
import onnxruntime

INT8_NET = "pose-c5-int8conv.onnx"
FLOAT_NET = "pose-c5.onnx"
OUT = "pose-c5-u7.bin"
TOP = 127  # the 7-bit side of WebAssembly's i32x4.relaxed_dot_i8x16_i7x16_add_s


def layers(m: onnx.ModelProto):
    """Each convolution of the int8 net with its weights, input step and group norm."""
    val = {i.name: numpy_helper.to_array(i) for i in m.graph.initializer}
    for n in m.graph.node:
        if n.op_type == "Constant":
            val[n.output[0]] = numpy_helper.to_array(n.attribute[0].t)
    made = {o: n for n in m.graph.node for o in n.output}
    users: dict[str, list] = {}
    for n in m.graph.node:
        for x in n.input:
            users.setdefault(x, []).append(n)

    def next_op(x, op):
        found = [n for n in users.get(x, []) if n.op_type == op]
        assert len(found) == 1, f"{x} goes to {len(found)} {op}"
        return found[0]

    out = []
    for n in m.graph.node:
        if n.op_type != "Conv":
            continue
        attrs = {a.name: onnx.helper.get_attribute_value(a) for a in n.attribute}
        assert attrs["kernel_shape"] == [3, 3] and attrs["pads"] == [1, 1, 1, 1] and attrs.get("group", 1) == 1 and len(n.input) == 2, n.name
        assert attrs["strides"][0] == attrs["strides"][1] and attrs.get("dilations", [1, 1]) == [1, 1], n.name
        stride = attrs["strides"][0]
        w = made.get(n.input[1])
        if w is not None and w.op_type == "DequantizeLinear":
            q, step, zero = val[w.input[0]], val[w.input[1]], val[w.input[2]]
            axis = {a.name: onnx.helper.get_attribute_value(a) for a in w.attribute}.get("axis", 1)
            assert q.dtype == np.int8 and not zero.any() and step.shape == (q.shape[0],) and axis == 0, n.name
            src = made[n.input[0]]
            zp = val[src.input[2]]
            assert src.op_type == "DequantizeLinear" and zp.dtype == np.uint8 and zp == 0, f"{n.name}'s input is not unsigned 8-bit from zero"
            in_step = float(val[src.input[1]]) * 255 / TOP
            weights = (q, step.astype(np.float32))
        else:
            weights, in_step = val[n.input[1]].astype(np.float32), 0.0
        x = n.output[0]
        if any(u.op_type == "QuantizeLinear" for u in users.get(x, [])):
            x = next_op(next_op(x, "QuantizeLinear").output[0], "DequantizeLinear").output[0]
        norm = next_op(next_op(x, "Reshape").output[0], "InstanceNormalization")
        eps = {a.name: onnx.helper.get_attribute_value(a) for a in norm.attribute}.get("epsilon", 1e-5)
        assert abs(eps - 1e-5) < 1e-12, f"{norm.name}: epsilon {eps}, where the engine takes 1e-5"
        assert list(val[next_op(x, "Reshape").input[1]]) == [0, 8, -1]
        mul = next_op(next_op(norm.output[0], "Reshape").output[0], "Mul")
        add = next_op(mul.output[0], "Add")
        clip = next_op(add.output[0], "Clip")
        assert float(val[clip.input[1]]) == 0 and float(val[clip.input[2]]) == 6
        out.append(dict(stride=stride, in_step=in_step, weights=weights, gs=val[norm.input[1]], gb=val[norm.input[2]],
                        cs=val[mul.input[1]].reshape(-1), cb=val[add.input[1]].reshape(-1)))
    gemms = sorted((n for n in m.graph.node if n.op_type == "Gemm"), key=lambda n: val[n.input[1]].shape[0])
    for g in gemms:
        attrs = {a.name: onnx.helper.get_attribute_value(a) for a in g.attribute}
        assert attrs.get("transB") == 1 and attrs.get("alpha", 1.0) == 1.0 and attrs.get("beta", 1.0) == 1.0 and not attrs.get("transA"), g.name
    heads = [(val[g.input[1]].astype(np.float32), val[g.input[2]].astype(np.float32)) for g in gemms]
    return out, heads


def write(path: Path, convs, heads) -> None:
    b = bytearray(b"HSPN" + struct.pack("<II", 1, len(convs)))
    f32 = lambda a: np.ascontiguousarray(a, dtype="<f4").tobytes()
    for L in convs:
        w = L["weights"]
        shape = (w[0] if isinstance(w, tuple) else w).shape
        b += struct.pack("<IIIf", shape[0], shape[1], L["stride"], L["in_step"])
        b += f32(L["gs"]) + f32(L["gb"]) + f32(L["cs"]) + f32(L["cb"])
        if isinstance(w, tuple):
            b += f32(w[1]) + np.ascontiguousarray(w[0], dtype=np.int8).tobytes()
        else:
            b += f32(w)
    for w, bias in heads:
        b += f32(w) + f32(bias)
    path.write_bytes(bytes(b))


def conv(x, w, stride):
    """x [C, H, W], w [O, C, 3, 3], padded by 1."""
    c, h, wd = x.shape
    xp = np.pad(x, ((0, 0), (1, 1), (1, 1)))
    ho, wo = (h - 1) // stride + 1, (wd - 1) // stride + 1
    cols = np.empty((c, 3, 3, ho, wo), np.float64)
    for i in range(3):
        for j in range(3):
            cols[:, i, j] = xp[:, i:i + stride * ho:stride, j:j + stride * wo:stride]
    return (w.reshape(w.shape[0], -1).astype(np.float64) @ cols.reshape(c * 9, -1)).reshape(-1, ho, wo)


def run(convs, heads, x):
    """The 7-bit net, as crates/headshot-posenet runs it."""
    def layer(x, L):
        w = L["weights"]
        if isinstance(w, tuple):
            q = np.clip(np.floor(x / L["in_step"] + 0.5), 0, TOP)
            y = conv(q, w[0].astype(np.float64), L["stride"]) * (L["in_step"] * w[1].astype(np.float64))[:, None, None]
        else:
            y = conv(x, w, L["stride"])
        g = y.reshape(8, -1)
        g = (g - g.mean(1, keepdims=True)) / np.sqrt(g.var(1, keepdims=True) + 1e-5) * L["gs"][:, None] + L["gb"][:, None]
        return np.clip(g.reshape(y.shape) * L["cs"][:, None, None] + L["cb"][:, None, None], 0, 6)
    c = convs
    h = layer(x[None], c[0])
    a = layer(h, c[1]); h = a + layer(a, c[2])
    a = layer(h, c[3]); h = a + layer(a, c[4])
    a = layer(h, c[5]); h = a + layer(a, c[6]); h = h + layer(h, c[7])
    a = layer(h, c[8]); h = a + layer(a, c[9])
    f = h.mean((1, 2))
    pos = heads[0][0] @ f + heads[0][1]
    q = heads[1][0] @ f + heads[1][1]
    return pos, q / np.linalg.norm(q)


def check(convs, heads, float_net: Path) -> tuple[float, float]:
    """The worst rotation (degrees) and position-size difference from the float net, on crops of
    smoothed noise brightened as the tracker brightens a crop."""
    rng = np.random.default_rng(0)
    session = onnxruntime.InferenceSession(str(float_net), providers=["CPUExecutionProvider"])
    worst_deg, worst_pos = 0.0, 0.0
    for _ in range(6):
        img = rng.uniform(0, 1, (33, 33))
        img = np.kron(img, np.ones((4, 4)))[:129, :129]
        x = (img * 0.9 - 0.5).astype(np.float32)
        want_pos, want_q = session.run(["pos_size", "quat"], {"input": x[None, None]})
        pos, q = run(convs, heads, x)
        worst_deg = max(worst_deg, float(np.degrees(2 * np.arccos(min(1.0, abs(float(np.dot(q, want_q[0]))))))))
        worst_pos = max(worst_pos, float(np.abs(pos - want_pos[0]).max()))
    return worst_deg, worst_pos


def main() -> None:
    src, out = Path(sys.argv[1]), Path(sys.argv[2])
    out.mkdir(parents=True, exist_ok=True)
    convs, heads = layers(onnx.load(src / INT8_NET))
    assert len(convs) == 10 and [L["stride"] for L in convs] == [2, 2, 1, 2, 1, 2, 1, 1, 2, 1], f"{INT8_NET} is not laid out as crates/headshot-posenet runs it"
    deg, pos = check(convs, heads, src / FLOAT_NET)
    # pose-c4's int8 net itself is half to three quarters of a degree from the float net at the median on real crops.
    assert deg < 2.0 and pos < 0.05, f"{INT8_NET}: the 7-bit net is {deg:.2f} degrees and {pos:.3f} from the float net"
    write(out / OUT, convs, heads)
    print(f"{out / OUT}: from {INT8_NET}; on 6 noise crops the 7-bit net is within {deg:.2f} degrees and {pos:.3f} of {FLOAT_NET}")


if __name__ == "__main__":
    main()
