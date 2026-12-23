// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// The C API (crates/headshot-engine/include/headshot_engine.h), one to one. Structs are laid out
// as the header lays them out; strings go in as NUL-terminated UTF-8 and come out into buffers.

using System;
using System.Runtime.InteropServices;

namespace Itsloopyo.Headshot
{
    internal static class Native
    {
        const string Library = "headshot_engine";

        public const uint AbiVersion = 1;

        [StructLayout(LayoutKind.Sequential)]
        public struct Config
        {
            public uint size;
            public int backend;
            public IntPtr models_dir;
            public IntPtr coreml_dir;
            public IntPtr onnxruntime_path;
            public double fov_deg;
            public int normal_priority;
            public int pose_reads;
            public int camera_tilt;
        }

        [StructLayout(LayoutKind.Sequential)]
        public struct Pose
        {
            public uint size;
            public int recentered;
            public double x, y, z;
            public double yaw, pitch, roll;
            public float qw, qx, qy, qz;
            public long capture_ns;
        }

        [StructLayout(LayoutKind.Sequential)]
        public struct Poll
        {
            public uint size;
            public int state;
            public int tracking;
            public int has_pose;
            public Pose pose;
            public ulong frames_read;
            public ulong poses;
            public float rate_hz;
            public float latency_p50_ms;
            public float latency_p95_ms;
            public float camera_hz;
            public ulong late_frames;
            public ulong late_poses;
            public float lock_on;
            public uint reserved;
        }

        [StructLayout(LayoutKind.Sequential)]
        public struct Event
        {
            public uint size;
            public int type;
            public uint message_len;
            public uint width;
            public uint height;
            public uint reserved;
            public double fps;
            public ulong count;
        }

        [DllImport(Library)] public static extern uint headshot_engine_abi_version();
        [DllImport(Library)] public static extern UIntPtr headshot_engine_version(byte[] buf, UIntPtr cap);
        [DllImport(Library)] public static extern long headshot_engine_now_ns();
        [DllImport(Library)] public static extern UIntPtr headshot_engine_last_error(byte[] buf, UIntPtr cap);

        [DllImport(Library)] public static extern int headshot_session_new(ref Config config, out IntPtr session);
        [DllImport(Library)] public static extern void headshot_session_free(IntPtr session);
        [DllImport(Library)] public static extern int headshot_session_poll(IntPtr session, ref Poll poll);
        [DllImport(Library)] public static extern int headshot_session_pose_at(IntPtr session, long nowNs, ref Pose pose);
        [DllImport(Library)] public static extern int headshot_session_next_event(IntPtr session, ref Event e, byte[] message, UIntPtr cap);
        [DllImport(Library)] public static extern int headshot_session_list_cameras(IntPtr session);
        [DllImport(Library)] public static extern int headshot_session_camera_count(IntPtr session);
        [DllImport(Library)] public static extern int headshot_session_camera_at(IntPtr session, uint index, byte[] id, UIntPtr idCap, byte[] label, UIntPtr labelCap);
        [DllImport(Library)] public static extern int headshot_session_camera(IntPtr session, byte[] id, UIntPtr idCap, byte[] label, UIntPtr labelCap);
        [DllImport(Library)] public static extern int headshot_session_start(IntPtr session, byte[] cameraId);
        [DllImport(Library)] public static extern int headshot_session_stop(IntPtr session);
        [DllImport(Library)] public static extern int headshot_session_push_frame(IntPtr session, byte[] luma, UIntPtr stride, uint width, uint height, long captureNs);
        [DllImport(Library)] public static extern int headshot_session_recenter(IntPtr session);
        [DllImport(Library)] public static extern int headshot_session_set_fov(IntPtr session, double fovDeg);
        [DllImport(Library)] public static extern int headshot_session_fov(IntPtr session, out double fovDeg, out double measuredFovDeg);
        [DllImport(Library)] public static extern int headshot_session_set_measured_fov(IntPtr session, double fovDeg);
        [DllImport(Library)] public static extern int headshot_session_measure_tilt(IntPtr session);
        [DllImport(Library)] public static extern int headshot_session_set_pushed_camera(IntPtr session, byte[] cameraId);
        [DllImport(Library)] public static extern int headshot_session_set_smoothing(IntPtr session, byte[] filter, double amount, double headlockMoves, double afterHeadlock, byte[] afterHeadlockFilter);
        [DllImport(Library)] public static extern int headshot_session_set_centre(IntPtr session, byte[] kept);
        [DllImport(Library)] public static extern int headshot_session_kept(IntPtr session, byte[] buf, UIntPtr cap);
        [DllImport(Library)] public static extern int headshot_session_set_opentrack_port(IntPtr session, int port);
        [DllImport(Library)] public static extern int headshot_session_set_opentrack_local_only(IntPtr session, int localOnly);
        [DllImport(Library)] public static extern int headshot_session_set_response(IntPtr session, int axis, double sensitivity, int linked, double[] pos, uint posCount, double[] neg, uint negCount);
        [DllImport(Library)] public static extern int headshot_session_set_response_preset(IntPtr session, byte[] preset);
        [DllImport(Library)] public static extern int headshot_session_set_opentrack_response(IntPtr session, int on);
        [DllImport(Library)] public static extern int headshot_session_source(IntPtr session);

        /// <summary>NUL-terminated UTF-8, or null for null.</summary>
        public static byte[] Utf8(string s)
        {
            if (s == null) return null;
            var bytes = new byte[System.Text.Encoding.UTF8.GetByteCount(s) + 1];
            System.Text.Encoding.UTF8.GetBytes(s, 0, s.Length, bytes, 0);
            return bytes;
        }

        /// <summary>The UTF-8 string in a buffer, up to its NUL.</summary>
        public static string FromUtf8(byte[] buf)
        {
            int n = Array.IndexOf(buf, (byte)0);
            return System.Text.Encoding.UTF8.GetString(buf, 0, n < 0 ? buf.Length : n);
        }

        public static string LastError()
        {
            var buf = new byte[2048];
            headshot_engine_last_error(buf, (UIntPtr)buf.Length);
            return FromUtf8(buf);
        }
    }
}
