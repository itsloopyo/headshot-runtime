# SPDX-License-Identifier: LicenseRef-Headshot-Runtime
# Copyright (c) 2026 itsloopyo

# Python for the model tools: pinned onnx, numpy and protobuf, and an ONNX Runtime from before 1.29, whose official builds began sending telemetry. Wheels only, so no package runs
# a build script on install, and every package pinned, so a rebuild resolves nothing new.
FROM python:3.12.12-slim-bookworm@sha256:593bd06efe90efa80dc4eee3948be7c0fde4134606dd40d8dd8dbcade98e669c
RUN pip install --no-cache-dir --only-binary :all: --no-deps flatbuffers==25.12.19 ml_dtypes==0.6.0 numpy==2.0.2 onnx==1.22.0 onnxruntime==1.26.0 packaging==26.3 protobuf==7.35.1 typing_extensions==4.16.0 
